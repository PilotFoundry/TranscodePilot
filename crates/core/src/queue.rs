use crate::error::{CoreError, Result};
use crate::history::{HistoryRecord, HistoryStore};
use crate::hw::{HwCapabilities, ToolPaths};
use crate::image_pdf::{
    convert_image, images_to_pdf, merge_pdfs, pdf_to_images, video_to_animated_webp_pure_rust,
};
use crate::job::{
    ConversionGroup, GroupOptions, ItemOverrides, JobStatus, OutputDestination, ProgressEvent,
    QueueItem,
};
use crate::media::probe_media;
use crate::planner::{build_ffmpeg_plan, build_stitch_plan};
use crate::preset::{Preset, PresetKind, PresetRegistry};
use crate::publish::OutputReservation;
use crate::runner::run_ffmpeg_plan;
use chrono::Utc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex, Notify, RwLock, Semaphore};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_MAX_CONCURRENCY: usize = 4;

struct ActiveJobGuard {
    active_jobs: Arc<AtomicUsize>,
    idle_notify: Arc<Notify>,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if self.active_jobs.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.idle_notify.notify_waiters();
        }
    }
}

pub struct ConversionQueueManager {
    tools: ToolPaths,
    hw: HwCapabilities,
    registry: Arc<RwLock<PresetRegistry>>,
    groups: Arc<RwLock<Vec<ConversionGroup>>>,
    history: Arc<HistoryStore>,
    max_concurrency: Arc<RwLock<usize>>,
    default_output_dir: Arc<RwLock<Option<PathBuf>>>,
    active_tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
    active_jobs: Arc<AtomicUsize>,
    idle_notify: Arc<Notify>,
    events_tx: broadcast::Sender<ProgressEvent>,
}

impl ConversionQueueManager {
    pub fn new(
        tools: ToolPaths,
        hw: HwCapabilities,
        registry: PresetRegistry,
        history: HistoryStore,
        max_concurrency: usize,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(512);
        Self {
            tools,
            hw,
            registry: Arc::new(RwLock::new(registry)),
            groups: Arc::new(RwLock::new(Vec::new())),
            history: Arc::new(history),
            max_concurrency: Arc::new(RwLock::new(max_concurrency.clamp(1, 16))),
            default_output_dir: Arc::new(RwLock::new(None)),
            active_tokens: Arc::new(Mutex::new(HashMap::new())),
            active_jobs: Arc::new(AtomicUsize::new(0)),
            idle_notify: Arc::new(Notify::new()),
            events_tx,
        }
    }

    pub async fn set_default_output_dir(&self, dir: Option<PathBuf>) {
        *self.default_output_dir.write().await = dir;
    }

    pub async fn default_output_dir(&self) -> Option<PathBuf> {
        self.default_output_dir.read().await.clone()
    }

    pub fn tools(&self) -> &ToolPaths {
        &self.tools
    }

    pub fn hw(&self) -> &HwCapabilities {
        &self.hw
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ProgressEvent> {
        self.events_tx.subscribe()
    }

    pub fn active_job_count(&self) -> usize {
        self.active_jobs.load(Ordering::SeqCst)
    }

    pub async fn set_max_concurrency(&self, n: usize) {
        *self.max_concurrency.write().await = n.clamp(1, 16);
    }

    pub async fn max_concurrency(&self) -> usize {
        *self.max_concurrency.read().await
    }

    pub async fn list_presets(&self) -> Vec<Preset> {
        self.registry.read().await.list().to_vec()
    }

    pub async fn upsert_custom_preset(&self, preset: Preset) -> Result<()> {
        self.registry.write().await.upsert_custom(preset)
    }

    pub async fn delete_custom_preset(&self, id: &str) -> Result<bool> {
        self.registry.write().await.delete_custom(id)
    }

    pub async fn list_groups(&self) -> Vec<ConversionGroup> {
        self.groups.read().await.clone()
    }

    pub fn history(&self) -> &HistoryStore {
        &self.history
    }

    /// Add files to queue; if `target_group_id` is None, automatically groups by `MediaKind`.
    pub async fn add_files(
        &self,
        paths: &[PathBuf],
        target_group_id: Option<&str>,
        create_new_group: bool,
    ) -> Result<Vec<ConversionGroup>> {
        let mut probed = Vec::new();
        for p in paths {
            let tools = self.tools.clone();
            let path_c = p.clone();
            let info = tokio::task::spawn_blocking(move || probe_media(&tools, &path_c))
                .await
                .map_err(|e| CoreError::ProbeFailed {
                    path: p.display().to_string(),
                    detail: e.to_string(),
                })??;
            probed.push(info);
        }

        let default_dest = match self.default_output_dir.read().await.clone() {
            Some(dir) => OutputDestination::Directory(dir),
            None => OutputDestination::SameAsSource,
        };
        let default_opts = GroupOptions {
            destination: default_dest,
            ..Default::default()
        };

        let mut groups = self.groups.write().await;

        if let Some(gid) = target_group_id {
            if let Some(g) = groups.iter_mut().find(|g| g.id == gid) {
                for info in probed {
                    g.items.push(new_queue_item(info));
                }
                return Ok(groups.clone());
            }
        }

        if create_new_group && !probed.is_empty() {
            let kind = probed[0].kind;
            let gid = uuid::Uuid::new_v4().to_string();
            let items = probed.into_iter().map(new_queue_item).collect();
            groups.push(ConversionGroup {
                id: gid,
                name: format!("{} Group", kind.default_group_title()),
                kind,
                preset_id: kind.default_preset_id().into(),
                options: default_opts,
                items,
            });
            return Ok(groups.clone());
        }

        for info in probed {
            let kind = info.kind;
            if let Some(existing) = groups.iter_mut().find(|g| g.kind == kind) {
                existing.items.push(new_queue_item(info));
            } else {
                groups.push(ConversionGroup {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: kind.default_group_title().into(),
                    kind,
                    preset_id: kind.default_preset_id().into(),
                    options: default_opts.clone(),
                    items: vec![new_queue_item(info)],
                });
            }
        }

        Ok(groups.clone())
    }

    pub async fn update_group(
        &self,
        group_id: &str,
        name: Option<String>,
        preset_id: Option<String>,
        options: Option<GroupOptions>,
    ) -> Result<ConversionGroup> {
        if let Some(ref pid) = preset_id {
            self.registry.read().await.get(pid)?;
        }
        let mut groups = self.groups.write().await;
        let g = groups
            .iter_mut()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("group not found: {group_id}")))?;
        if let Some(n) = name {
            g.name = n;
        }
        if let Some(p) = preset_id {
            g.preset_id = p;
        }
        if let Some(o) = options {
            g.options = o;
        }
        Ok(g.clone())
    }

    pub async fn update_item_overrides(
        &self,
        group_id: &str,
        item_id: &str,
        overrides: ItemOverrides,
    ) -> Result<QueueItem> {
        let mut groups = self.groups.write().await;
        let g = groups
            .iter_mut()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("group not found: {group_id}")))?;
        let item = g
            .items
            .iter_mut()
            .find(|i| i.id == item_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("item not found: {item_id}")))?;
        item.overrides = overrides;
        Ok(item.clone())
    }

    pub async fn remove_item(&self, group_id: &str, item_id: &str) -> Result<Vec<ConversionGroup>> {
        self.cancel_item(item_id).await;
        let mut groups = self.groups.write().await;
        if let Some(g) = groups.iter_mut().find(|g| g.id == group_id) {
            g.items.retain(|i| i.id != item_id);
        }
        groups.retain(|g| !g.items.is_empty());
        Ok(groups.clone())
    }

    pub async fn remove_group(&self, group_id: &str) -> Result<Vec<ConversionGroup>> {
        let item_ids: Vec<String> = {
            let groups = self.groups.read().await;
            groups
                .iter()
                .find(|g| g.id == group_id)
                .map(|g| g.items.iter().map(|i| i.id.clone()).collect())
                .unwrap_or_default()
        };
        for iid in item_ids {
            self.cancel_item(&iid).await;
        }
        let mut groups = self.groups.write().await;
        groups.retain(|g| g.id != group_id);
        Ok(groups.clone())
    }

    pub async fn clear_finished(&self) -> Vec<ConversionGroup> {
        let mut groups = self.groups.write().await;
        for g in groups.iter_mut() {
            g.items.retain(|i| i.status != JobStatus::Completed);
        }
        groups.retain(|g| !g.items.is_empty());
        groups.clone()
    }

    /// Reset a single completed/failed/cancelled item back to Pending so it can be reconverted or retried.
    pub async fn reset_item(&self, group_id: &str, item_id: &str) -> Result<Vec<ConversionGroup>> {
        let mut groups = self.groups.write().await;
        let g = groups
            .iter_mut()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("group not found: {group_id}")))?;
        let item = g
            .items
            .iter_mut()
            .find(|i| i.id == item_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("item not found: {item_id}")))?;
        if item.status == JobStatus::Running {
            return Err(CoreError::InvalidConfig("item is currently running".into()));
        }
        item.status = JobStatus::Pending;
        item.progress = 0.0;
        item.speed = None;
        item.eta_secs = None;
        item.error = None;
        Ok(groups.clone())
    }

    /// Reset every non-running item in a group back to Pending for group reconversion.
    pub async fn reset_group(&self, group_id: &str) -> Result<Vec<ConversionGroup>> {
        let mut groups = self.groups.write().await;
        let g = groups
            .iter_mut()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::InvalidConfig(format!("group not found: {group_id}")))?;
        for item in &mut g.items {
            if item.status != JobStatus::Running {
                item.status = JobStatus::Pending;
                item.progress = 0.0;
                item.speed = None;
                item.eta_secs = None;
                item.error = None;
            }
        }
        Ok(groups.clone())
    }

    pub async fn cancel_item(&self, item_id: &str) -> bool {
        let tokens = self.active_tokens.lock().await;
        if let Some(tok) = tokens.get(item_id) {
            tok.cancel();
            true
        } else {
            false
        }
    }

    pub async fn cancel_all(&self) {
        let tokens = self.active_tokens.lock().await;
        for tok in tokens.values() {
            tok.cancel();
        }
    }

    /// Cancel all active conversions and wait up to `max_wait` for child processes and temp files to finish cleaning up.
    pub async fn cancel_all_and_wait(&self, max_wait: Duration) -> bool {
        self.cancel_all().await;
        if self.active_job_count() == 0 {
            return true;
        }
        let deadline = tokio::time::Instant::now() + max_wait;
        loop {
            let notified = self.idle_notify.notified();
            if self.active_job_count() == 0 {
                return true;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return self.active_job_count() == 0;
            }
            let _ = tokio::time::timeout(remaining, notified).await;
        }
    }

    /// Atomically claim and convert all pending/failed/cancelled items across all groups (or a specific group).
    /// Calling `run_queue` concurrently is safe: items already claimed as `Running` are never double-scheduled.
    pub async fn run_queue(&self, only_group_id: Option<&str>) -> Result<Vec<ConversionGroup>> {
        enum WorkUnit {
            Single {
                group_id: String,
                item: QueueItem,
                preset: Preset,
                opts: GroupOptions,
            },
            Stitched {
                group: ConversionGroup,
                preset: Preset,
            },
        }

        let concurrency = *self.max_concurrency.read().await;
        let sem = Arc::new(Semaphore::new(concurrency));

        // Atomically claim eligible items under the write lock before spawning any worker.
        let mut units = Vec::new();
        {
            let registry = self.registry.read().await;
            let mut groups = self.groups.write().await;

            for group in groups.iter_mut() {
                if only_group_id.is_some_and(|id| group.id != id) {
                    continue;
                }
                let preset = registry.get(&group.preset_id)?.clone();

                let is_group_merge = (group.options.stitch && group.items.len() >= 2)
                    || (preset.kind == PresetKind::PdfMerge && group.items.len() >= 2);

                if is_group_merge {
                    let any_running = group.items.iter().any(|i| i.status == JobStatus::Running);
                    let any_runnable = group
                        .items
                        .iter()
                        .any(|i| !matches!(i.status, JobStatus::Completed | JobStatus::Running));
                    if !any_running && any_runnable {
                        for it in &mut group.items {
                            it.status = JobStatus::Running;
                            it.progress = 0.0;
                            it.error = None;
                        }
                        units.push(WorkUnit::Stitched {
                            group: group.clone(),
                            preset,
                        });
                    }
                    continue;
                }

                for item in &mut group.items {
                    if matches!(item.status, JobStatus::Completed | JobStatus::Running) {
                        continue;
                    }
                    item.status = JobStatus::Running;
                    item.progress = 0.0;
                    item.error = None;
                    units.push(WorkUnit::Single {
                        group_id: group.id.clone(),
                        item: item.clone(),
                        preset: preset.clone(),
                        opts: group.options.clone(),
                    });
                }
            }
        }

        let mut handles = Vec::with_capacity(units.len());
        for unit in units {
            self.active_jobs.fetch_add(1, Ordering::SeqCst);
            let guard = ActiveJobGuard {
                active_jobs: self.active_jobs.clone(),
                idle_notify: self.idle_notify.clone(),
            };
            let sem_c = sem.clone();
            let ctx = self.task_ctx();
            handles.push(tokio::spawn(async move {
                let _guard = guard;
                let _permit = sem_c.acquire_owned().await.ok();
                match unit {
                    WorkUnit::Single {
                        group_id,
                        item,
                        preset,
                        opts,
                    } => ctx.run_single_item(group_id, item, preset, opts).await,
                    WorkUnit::Stitched { group, preset } => {
                        ctx.run_stitched_group(group, preset).await
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        Ok(self.groups.read().await.clone())
    }

    fn task_ctx(&self) -> TaskCtx {
        TaskCtx {
            tools: self.tools.clone(),
            hw: self.hw.clone(),
            groups: self.groups.clone(),
            history: self.history.clone(),
            active_tokens: self.active_tokens.clone(),
            events_tx: self.events_tx.clone(),
        }
    }
}

#[derive(Clone)]
struct TaskCtx {
    tools: ToolPaths,
    hw: HwCapabilities,
    groups: Arc<RwLock<Vec<ConversionGroup>>>,
    history: Arc<HistoryStore>,
    active_tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
    events_tx: broadcast::Sender<ProgressEvent>,
}

impl TaskCtx {
    async fn update_item_state(&self, ev: ProgressEvent) {
        {
            let mut groups = self.groups.write().await;
            if let Some(g) = groups.iter_mut().find(|g| g.id == ev.group_id) {
                if let Some(it) = g.items.iter_mut().find(|i| i.id == ev.item_id) {
                    it.status = ev.status;
                    it.progress = ev.percent;
                    it.speed = ev.speed.clone();
                    it.eta_secs = ev.eta_secs;
                    if !ev.output_paths.is_empty() {
                        it.output_paths = ev.output_paths.clone();
                    }
                    it.used_hw_accel = ev.used_hw_accel;
                    if ev.status == JobStatus::Failed || ev.status == JobStatus::Cancelled {
                        it.error = ev.message.clone();
                    } else if ev.status == JobStatus::Running {
                        it.error = None;
                    }
                }
            }
        }
        let _ = self.events_tx.send(ev);
    }

    async fn run_single_item(
        &self,
        group_id: String,
        item: QueueItem,
        preset: Preset,
        opts: GroupOptions,
    ) {
        let token = CancellationToken::new();
        {
            self.active_tokens
                .lock()
                .await
                .insert(item.id.clone(), token.clone());
        }

        self.update_item_state(ProgressEvent {
            group_id: group_id.clone(),
            item_id: item.id.clone(),
            status: JobStatus::Running,
            percent: 0.0,
            speed: None,
            eta_secs: None,
            output_paths: Vec::new(),
            used_hw_accel: false,
            message: None,
        })
        .await;

        let result: Result<(Vec<PathBuf>, bool)> = match preset.kind {
            PresetKind::Image => {
                match OutputReservation::reserve(
                    &item.media.path,
                    &preset.extension,
                    &opts.destination,
                    opts.overwrite,
                    None,
                ) {
                    Ok(reservation) => {
                        let t = self.tools.clone();
                        let inp = item.media.path.clone();
                        let tmp_out = reservation.temp_path().to_path_buf();
                        let fmt = preset.container.clone();
                        let opts_c = opts.clone();
                        let ov = item.overrides.clone();
                        let tok = token.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            convert_image(&t, &inp, &tmp_out, &fmt, &opts_c, &ov, &tok)
                        })
                        .await
                        .map_err(|e| CoreError::Image(e.to_string()));
                        match res {
                            Ok(Ok(())) => reservation.commit().map(|p| (vec![p], false)),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            PresetKind::PdfFromImages => {
                match OutputReservation::reserve(
                    &item.media.path,
                    &preset.extension,
                    &opts.destination,
                    opts.overwrite,
                    None,
                ) {
                    Ok(reservation) => {
                        let t = self.tools.clone();
                        let inp = vec![item.media.path.clone()];
                        let tmp_out = reservation.temp_path().to_path_buf();
                        let opts_c = opts.clone();
                        let tok = token.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            images_to_pdf(&t, &inp, &tmp_out, &opts_c, &tok)
                        })
                        .await
                        .map_err(|e| CoreError::Pdf(e.to_string()));
                        match res {
                            Ok(Ok(())) => reservation.commit().map(|p| (vec![p], false)),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            PresetKind::PdfMerge => {
                match OutputReservation::reserve(
                    &item.media.path,
                    &preset.extension,
                    &opts.destination,
                    opts.overwrite,
                    Some("merged"),
                ) {
                    Ok(reservation) => {
                        let inp = vec![item.media.path.clone()];
                        let tmp_out = reservation.temp_path().to_path_buf();
                        let tok = token.clone();
                        let res = tokio::task::spawn_blocking(move || merge_pdfs(&inp, &tmp_out, &tok))
                            .await
                            .map_err(|e| CoreError::Pdf(e.to_string()));
                        match res {
                            Ok(Ok(())) => reservation.commit().map(|p| (vec![p], false)),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            PresetKind::PdfToImages => {
                let out_dir = match &opts.destination {
                    OutputDestination::SameAsSource => item
                        .media
                        .path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from(".")),
                    OutputDestination::Directory(d) => d.clone(),
                };
                let t = self.tools.clone();
                let inp = item.media.path.clone();
                let fmt = preset.container.clone();
                let dpi = opts.pdf_dpi;
                let q = opts.quality;
                let overwrite = opts.overwrite;
                let tok = token.clone();
                let res = tokio::task::spawn_blocking(move || {
                    pdf_to_images(&t, &inp, &out_dir, &fmt, dpi, q, overwrite, &tok)
                })
                .await
                .map_err(|e| CoreError::Pdf(e.to_string()));
                match res {
                    Ok(Ok(paths)) => Ok((paths, false)),
                    Ok(Err(e)) => Err(e),
                    Err(e) => Err(e),
                }
            }
            PresetKind::Animation
                if preset.video_codec.as_deref() == Some("webp_anim") && !self.hw.libwebp_anim =>
            {
                match OutputReservation::reserve(
                    &item.media.path,
                    &preset.extension,
                    &opts.destination,
                    opts.overwrite,
                    None,
                ) {
                    Ok(reservation) => {
                        let t = self.tools.clone();
                        let inp = item.media.path.clone();
                        let tmp_out = reservation.temp_path().to_path_buf();
                        let opts_c = opts.clone();
                        let ov = item.overrides.clone();
                        let tok = token.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            video_to_animated_webp_pure_rust(
                                &t, &inp, &tmp_out, &opts_c, &ov, &tok,
                            )
                        })
                        .await
                        .map_err(|e| CoreError::Image(e.to_string()));
                        match res {
                            Ok(Ok(())) => reservation.commit().map(|p| (vec![p], false)),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            _ => {
                match OutputReservation::reserve(
                    &item.media.path,
                    &preset.extension,
                    &opts.destination,
                    opts.overwrite,
                    None,
                ) {
                    Ok(reservation) => {
                        let tmp_out = reservation.temp_path().to_path_buf();
                        match build_ffmpeg_plan(
                            &item.media,
                            &tmp_out,
                            &preset,
                            &opts,
                            &item.overrides,
                            &self.hw,
                        ) {
                            Ok(plan) => {
                                let gid = group_id.clone();
                                let iid = item.id.clone();
                                let tx = self.events_tx.clone();
                                let groups_ref = self.groups.clone();
                                let used_hw = plan.used_hw_accel;
                                let run_res = run_ffmpeg_plan(
                                    &self.tools,
                                    &plan,
                                    &tmp_out,
                                    token.clone(),
                                    |sample| {
                                        let ev = ProgressEvent {
                                            group_id: gid.clone(),
                                            item_id: iid.clone(),
                                            status: JobStatus::Running,
                                            percent: sample.percent,
                                            speed: sample.speed,
                                            eta_secs: sample.eta_secs,
                                            output_paths: Vec::new(),
                                            used_hw_accel: used_hw,
                                            message: None,
                                        };
                                        if let Ok(mut g_lock) = groups_ref.try_write() {
                                            if let Some(g) =
                                                g_lock.iter_mut().find(|g| g.id == ev.group_id)
                                            {
                                                if let Some(it) =
                                                    g.items.iter_mut().find(|i| i.id == ev.item_id)
                                                {
                                                    it.progress = ev.percent;
                                                    it.speed = ev.speed.clone();
                                                    it.eta_secs = ev.eta_secs;
                                                }
                                            }
                                        }
                                        let _ = tx.send(ev);
                                    },
                                )
                                .await;
                                match run_res {
                                    Ok(outcome) => reservation
                                        .commit()
                                        .map(|final_p| (vec![final_p], outcome.used_hw_accel)),
                                    Err(e) => Err(e),
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
        };

        self.active_tokens.lock().await.remove(&item.id);

        match result {
            Ok((outputs, used_hw)) => {
                if opts.delete_source_after {
                    let _ = std::fs::remove_file(&item.media.path);
                }
                let _ = self.history.append(&HistoryRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    inputs: vec![item.media.path.clone()],
                    outputs: outputs.clone(),
                    preset_id: preset.id.clone(),
                    used_hw_accel: used_hw,
                    success: true,
                    error: None,
                });
                self.update_item_state(ProgressEvent {
                    group_id,
                    item_id: item.id,
                    status: JobStatus::Completed,
                    percent: 100.0,
                    speed: None,
                    eta_secs: Some(0.0),
                    output_paths: outputs,
                    used_hw_accel: used_hw,
                    message: None,
                })
                .await;
            }
            Err(CoreError::Cancelled) => {
                self.update_item_state(ProgressEvent {
                    group_id,
                    item_id: item.id,
                    status: JobStatus::Cancelled,
                    percent: 0.0,
                    speed: None,
                    eta_secs: None,
                    output_paths: Vec::new(),
                    used_hw_accel: false,
                    message: Some("Cancelled by user".into()),
                })
                .await;
            }
            Err(err) => {
                let msg = err.to_string();
                let _ = self.history.append(&HistoryRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    inputs: vec![item.media.path.clone()],
                    outputs: Vec::new(),
                    preset_id: preset.id.clone(),
                    used_hw_accel: false,
                    success: false,
                    error: Some(msg.clone()),
                });
                self.update_item_state(ProgressEvent {
                    group_id,
                    item_id: item.id,
                    status: JobStatus::Failed,
                    percent: 0.0,
                    speed: None,
                    eta_secs: None,
                    output_paths: Vec::new(),
                    used_hw_accel: false,
                    message: Some(msg),
                })
                .await;
            }
        }
    }

    async fn run_stitched_group(&self, group: ConversionGroup, preset: Preset) {
        let token = CancellationToken::new();
        {
            let mut lock = self.active_tokens.lock().await;
            for it in &group.items {
                lock.insert(it.id.clone(), token.clone());
            }
        }
        for it in &group.items {
            self.update_item_state(ProgressEvent {
                group_id: group.id.clone(),
                item_id: it.id.clone(),
                status: JobStatus::Running,
                percent: 0.0,
                speed: None,
                eta_secs: None,
                output_paths: Vec::new(),
                used_hw_accel: false,
                message: None,
            })
            .await;
        }

        let first_path = &group.items[0].media.path;
        let reservation = OutputReservation::reserve(
            first_path,
            &preset.extension,
            &group.options.destination,
            group.options.overwrite,
            Some("stitched"),
        );

        let inputs: Vec<PathBuf> = group.items.iter().map(|i| i.media.path.clone()).collect();
        let infos: Vec<_> = group.items.iter().map(|i| i.media.clone()).collect();

        let res: Result<(PathBuf, bool)> = match reservation {
            Err(e) => Err(e),
            Ok(reservation) => {
                let tmp_out = reservation.temp_path().to_path_buf();
                let inner: Result<bool> = match preset.kind {
                    PresetKind::PdfFromImages => {
                        let t = self.tools.clone();
                        let inp = inputs.clone();
                        let out_c = tmp_out.clone();
                        let opts = group.options.clone();
                        let tok = token.clone();
                        let r = tokio::task::spawn_blocking(move || {
                            images_to_pdf(&t, &inp, &out_c, &opts, &tok)
                        })
                        .await
                        .map_err(|e| CoreError::Pdf(e.to_string()));
                        match r {
                            Ok(Ok(())) => Ok(false),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    PresetKind::PdfMerge => {
                        let inp = inputs.clone();
                        let out_c = tmp_out.clone();
                        let tok = token.clone();
                        let r = tokio::task::spawn_blocking(move || merge_pdfs(&inp, &out_c, &tok))
                            .await
                            .map_err(|e| CoreError::Pdf(e.to_string()));
                        match r {
                            Ok(Ok(())) => Ok(false),
                            Ok(Err(e)) => Err(e),
                            Err(e) => Err(e),
                        }
                    }
                    _ => {
                        let list_file = std::env::temp_dir()
                            .join(format!("tp_concat_{}.txt", uuid::Uuid::new_v4()));
                        match build_stitch_plan(
                            &infos,
                            &tmp_out,
                            &preset,
                            &group.options,
                            &self.hw,
                            &list_file,
                        ) {
                            Ok(sp) => {
                                if let Some(content) = &sp.concat_list_content {
                                    if let Err(e) = std::fs::write(&list_file, content) {
                                        Err(CoreError::Io(e))
                                    } else {
                                        let run = run_ffmpeg_plan(
                                            &self.tools,
                                            &sp.plan,
                                            &tmp_out,
                                            token.clone(),
                                            |sample| {
                                                self.broadcast_stitch_progress(
                                                    &group,
                                                    sample,
                                                    sp.plan.used_hw_accel,
                                                );
                                            },
                                        )
                                        .await;
                                        let _ = std::fs::remove_file(&list_file);
                                        run.map(|o| o.used_hw_accel)
                                    }
                                } else {
                                    let run = run_ffmpeg_plan(
                                        &self.tools,
                                        &sp.plan,
                                        &tmp_out,
                                        token.clone(),
                                        |sample| {
                                            self.broadcast_stitch_progress(
                                                &group,
                                                sample,
                                                sp.plan.used_hw_accel,
                                            );
                                        },
                                    )
                                    .await;
                                    run.map(|o| o.used_hw_accel)
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                };
                match inner {
                    Ok(used_hw) => reservation.commit().map(|final_p| (final_p, used_hw)),
                    Err(e) => Err(e),
                }
            }
        };

        {
            let mut lock = self.active_tokens.lock().await;
            for it in &group.items {
                lock.remove(&it.id);
            }
        }

        match res {
            Ok((out_p, used_hw)) => {
                let _ = self.history.append(&HistoryRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    inputs,
                    outputs: vec![out_p.clone()],
                    preset_id: preset.id.clone(),
                    used_hw_accel: used_hw,
                    success: true,
                    error: None,
                });
                for it in &group.items {
                    self.update_item_state(ProgressEvent {
                        group_id: group.id.clone(),
                        item_id: it.id.clone(),
                        status: JobStatus::Completed,
                        percent: 100.0,
                        speed: None,
                        eta_secs: Some(0.0),
                        output_paths: vec![out_p.clone()],
                        used_hw_accel: used_hw,
                        message: None,
                    })
                    .await;
                }
            }
            Err(CoreError::Cancelled) => {
                for it in &group.items {
                    self.update_item_state(ProgressEvent {
                        group_id: group.id.clone(),
                        item_id: it.id.clone(),
                        status: JobStatus::Cancelled,
                        percent: 0.0,
                        speed: None,
                        eta_secs: None,
                        output_paths: Vec::new(),
                        used_hw_accel: false,
                        message: Some("Cancelled by user".into()),
                    })
                    .await;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let _ = self.history.append(&HistoryRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    inputs,
                    outputs: Vec::new(),
                    preset_id: preset.id.clone(),
                    used_hw_accel: false,
                    success: false,
                    error: Some(msg.clone()),
                });
                for it in &group.items {
                    self.update_item_state(ProgressEvent {
                        group_id: group.id.clone(),
                        item_id: it.id.clone(),
                        status: JobStatus::Failed,
                        percent: 0.0,
                        speed: None,
                        eta_secs: None,
                        output_paths: Vec::new(),
                        used_hw_accel: false,
                        message: Some(msg.clone()),
                    })
                    .await;
                }
            }
        }
    }

    fn broadcast_stitch_progress(
        &self,
        group: &ConversionGroup,
        sample: crate::runner::ProgressSample,
        used_hw_accel: bool,
    ) {
        if let Ok(mut g_lock) = self.groups.try_write() {
            if let Some(g) = g_lock.iter_mut().find(|g| g.id == group.id) {
                for it in &mut g.items {
                    it.progress = sample.percent;
                    it.speed = sample.speed.clone();
                    it.eta_secs = sample.eta_secs;
                }
            }
        }
        for it in &group.items {
            let _ = self.events_tx.send(ProgressEvent {
                group_id: group.id.clone(),
                item_id: it.id.clone(),
                status: JobStatus::Running,
                percent: sample.percent,
                speed: sample.speed.clone(),
                eta_secs: sample.eta_secs,
                output_paths: Vec::new(),
                used_hw_accel,
                message: None,
            });
        }
    }
}

fn new_queue_item(media: crate::media::MediaInfo) -> QueueItem {
    QueueItem {
        id: uuid::Uuid::new_v4().to_string(),
        media,
        overrides: ItemOverrides::default(),
        status: JobStatus::Pending,
        progress: 0.0,
        speed: None,
        eta_secs: None,
        output_paths: Vec::new(),
        used_hw_accel: false,
        error: None,
    }
}
