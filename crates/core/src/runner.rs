use crate::error::{CoreError, Result};
use crate::hw::ToolPaths;
use crate::planner::FfmpegPlan;
use std::io::Read;
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// Local-only FFmpeg/ffprobe input trust-boundary flags (prevents network fetches & unbounded probing).
pub const FFMPEG_INPUT_HARDENING: &[&str] = &[
    "-protocol_whitelist",
    "file,pipe",
    "-probesize",
    "64M",
    "-analyzeduration",
    "100000000",
];

pub const TIMEOUT_PROBE: Duration = Duration::from_secs(60);
pub const TIMEOUT_SVG: Duration = Duration::from_secs(30);
pub const TIMEOUT_ENCODE: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone)]
pub struct ProgressSample {
    pub percent: f32,
    pub speed: Option<String>,
    pub eta_secs: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub used_hw_accel: bool,
    pub fell_back_to_sw: bool,
}

/// Parse an `out_time_us` value from FFmpeg `-progress pipe:1`.
pub fn parse_progress_percent(out_time_us: i64, total_duration_secs: Option<f64>) -> f32 {
    let Some(dur) = total_duration_secs else {
        return 0.0;
    };
    if dur <= 0.0 || out_time_us <= 0 {
        return 0.0;
    }
    let current = (out_time_us as f64) / 1_000_000.0;
    ((current / dur) * 100.0).clamp(0.0, 99.5) as f32
}

pub fn parse_speed_multiplier(speed: &str) -> Option<f64> {
    let s = speed.trim().trim_end_matches('x');
    let v: f64 = s.parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// Execute a blocking external command in an isolated Unix process group with timeout and cancellation support.
pub fn run_command_bounded(
    program: &Path,
    args: &[String],
    timeout: Duration,
    cancel: Option<&CancellationToken>,
) -> Result<Output> {
    if cancel.is_some_and(|c| c.is_cancelled()) {
        return Err(CoreError::Cancelled);
    }

    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn()?;
    let pid = child.id();

    let mut stdout_pipe = child.stdout.take().expect("piped stdout");
    let mut stderr_pipe = child.stderr.take().expect("piped stderr");

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    let status = loop {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            kill_sync_process_group(pid, &mut child);
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(CoreError::Cancelled);
        }
        if started.elapsed() >= timeout {
            kill_sync_process_group(pid, &mut child);
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(CoreError::Timeout {
                secs: timeout.as_secs(),
                detail: program.display().to_string(),
            });
        }
        match child.try_wait()? {
            Some(st) => break st,
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn kill_sync_process_group(pid: u32, child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Safety: sending SIGKILL to the process group explicitly created with `process_group(0)`.
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub async fn run_ffmpeg_plan<F>(
    tools: &ToolPaths,
    plan: &FfmpegPlan,
    output_path: &Path,
    cancel: CancellationToken,
    on_progress: F,
) -> Result<RunOutcome>
where
    F: FnMut(ProgressSample) + Send,
{
    run_ffmpeg_plan_with_timeout(tools, plan, output_path, TIMEOUT_ENCODE, cancel, on_progress)
        .await
}

pub async fn run_ffmpeg_plan_with_timeout<F>(
    tools: &ToolPaths,
    plan: &FfmpegPlan,
    output_path: &Path,
    timeout: Duration,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<RunOutcome>
where
    F: FnMut(ProgressSample) + Send,
{
    match run_single(
        &tools.ffmpeg,
        &plan.primary_args,
        plan.duration_secs,
        output_path,
        timeout,
        cancel.clone(),
        &mut on_progress,
    )
    .await
    {
        Ok(()) => Ok(RunOutcome {
            used_hw_accel: plan.used_hw_accel,
            fell_back_to_sw: false,
        }),
        Err(CoreError::Cancelled) => Err(CoreError::Cancelled),
        Err(err @ CoreError::Timeout { .. }) => Err(err),
        Err(first_err) => {
            if let Some(fb) = &plan.fallback_args {
                let _ = std::fs::remove_file(output_path);
                run_single(
                    &tools.ffmpeg,
                    fb,
                    plan.duration_secs,
                    output_path,
                    timeout,
                    cancel,
                    &mut on_progress,
                )
                .await?;
                Ok(RunOutcome {
                    used_hw_accel: false,
                    fell_back_to_sw: true,
                })
            } else {
                Err(first_err)
            }
        }
    }
}

async fn run_single<F>(
    ffmpeg: &Path,
    raw_args: &[String],
    total_duration_secs: Option<f64>,
    output_path: &Path,
    timeout: Duration,
    cancel: CancellationToken,
    on_progress: &mut F,
) -> Result<()>
where
    F: FnMut(ProgressSample) + Send,
{
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-nostdin", "-progress", "pipe:1", "-nostats", "-loglevel", "error"]);
    cmd.args(raw_args);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd.spawn()?;
    let pid = child.id();

    let stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");

    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf).await;
        buf
    });

    let mut lines = BufReader::new(stdout).lines();
    let mut cur_time_us: i64 = 0;
    let mut cur_speed: Option<String> = None;
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                kill_process_group(pid, &mut child).await;
                let _ = std::fs::remove_file(output_path);
                return Err(CoreError::Cancelled);
            }
            _ = &mut deadline => {
                kill_process_group(pid, &mut child).await;
                let _ = std::fs::remove_file(output_path);
                return Err(CoreError::Timeout {
                    secs: timeout.as_secs(),
                    detail: "ffmpeg exceeded execution timeout".into(),
                });
            }
            next = lines.next_line() => {
                match next? {
                    None => break,
                    Some(line) => {
                        if let Some((k, v)) = line.split_once('=') {
                            match k.trim() {
                                "out_time_us" => {
                                    if let Ok(us) = v.trim().parse::<i64>() {
                                        cur_time_us = us;
                                    }
                                }
                                "speed" => {
                                    let s = v.trim();
                                    if !s.is_empty() && s != "N/A" {
                                        cur_speed = Some(s.to_string());
                                    }
                                }
                                "progress" => {
                                    let percent = if v.trim() == "end" {
                                        100.0
                                    } else {
                                        parse_progress_percent(cur_time_us, total_duration_secs)
                                    };
                                    let eta_secs = match (total_duration_secs, cur_speed.as_deref().and_then(parse_speed_multiplier)) {
                                        (Some(dur), Some(mult)) if dur > 0.0 => {
                                            let rem = (dur - (cur_time_us as f64 / 1_000_000.0)).max(0.0);
                                            Some(rem / mult)
                                        }
                                        _ => None,
                                    };
                                    on_progress(ProgressSample {
                                        percent,
                                        speed: cur_speed.clone(),
                                        eta_secs,
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    let status = tokio::select! {
        _ = cancel.cancelled() => {
            kill_process_group(pid, &mut child).await;
            let _ = std::fs::remove_file(output_path);
            return Err(CoreError::Cancelled);
        }
        _ = &mut deadline => {
            kill_process_group(pid, &mut child).await;
            let _ = std::fs::remove_file(output_path);
            return Err(CoreError::Timeout {
                secs: timeout.as_secs(),
                detail: "ffmpeg exceeded execution timeout".into(),
            });
        }
        st = child.wait() => st?,
    };

    let err_text = stderr_task.await.unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(output_path);
        let trimmed = err_text.trim();
        Err(CoreError::EncodeFailed {
            code: status.code(),
            detail: if trimmed.is_empty() {
                "ffmpeg exited with non-zero status".into()
            } else {
                trimmed.to_string()
            },
        })
    }
}

async fn kill_process_group(pid: Option<u32>, child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(p) = pid {
        // Safety: sending SIGKILL to the process group we explicitly created with `process_group(0)`.
        unsafe {
            libc::kill(-(p as libc::pid_t), libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}
