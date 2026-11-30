import "./styles.css";
import { api } from "./api";
import { detectLocale, dict, LOCALES, saveLocale, type Locale } from "./i18n";
import type {
  AppSettings,
  ConversionGroup,
  Flip,
  GroupOptions,
  HistoryRecord,
  MediaInfo,
  MediaMetadata,
  Preset,
  ProgressEvent,
  QualityTier,
  QueueItem,
  Rotate,
  SubtitleMode,
  SystemInfo,
} from "./types";

type TabId = "queue" | "tools" | "presets" | "history";

interface CustomPresetDraft {
  id: string;
  name: string;
  ext: string;
  desc: string;
  args: string;
}

interface AppStore {
  locale: Locale;
  tab: TabId;
  viewMode: "grid" | "list";
  dropToNewGroup: boolean;
  sys: SystemInfo | null;
  settings: AppSettings | null;
  presets: Preset[];
  groups: ConversionGroup[];
  history: HistoryRecord[];
  openOptionsGroupIds: Set<string>;
  // Utility tools & preset form draft state (preserved across renders)
  toolFaststartOut: string;
  toolAvImg: string;
  toolAvAud: string;
  toolAvOut: string;
  toolV2iInput: string;
  toolV2iFps: string;
  toolV2iFmt: string;
  toolV2iOut: string;
  toolTrackMedia: MediaInfo | null;
  toolTrackOut: string;
  toolMultiInput: string;
  toolMultiSelected: Set<string>;
  toolMultiOut: string;
  toolMeta: MediaMetadata | null;
  toolMetaInPlace: boolean;
  toolMetaStatus: string;
  customPresetDraft: CustomPresetDraft;
}

const DEFAULT_CUSTOM_PRESET_ARGS = "-c:v libx264 -crf 24 -preset fast -c:a aac -b:a 128k";

const state: AppStore = {
  locale: detectLocale(),
  tab: "queue",
  viewMode: "grid",
  dropToNewGroup: false,
  sys: null,
  settings: null,
  presets: [],
  groups: [],
  history: [],
  openOptionsGroupIds: new Set(),
  toolFaststartOut: "",
  toolAvImg: "",
  toolAvAud: "",
  toolAvOut: "",
  toolV2iInput: "",
  toolV2iFps: "1",
  toolV2iFmt: "png",
  toolV2iOut: "",
  toolTrackMedia: null,
  toolTrackOut: "",
  toolMultiInput: "",
  toolMultiSelected: new Set(["mp4-h264", "audio-mp3", "anim-gif"]),
  toolMultiOut: "",
  toolMeta: null,
  toolMetaInPlace: false,
  toolMetaStatus: "",
  customPresetDraft: {
    id: "",
    name: "",
    ext: "mp4",
    desc: "",
    args: DEFAULT_CUSTOM_PRESET_ARGS,
  },
};

const t = () => dict(state.locale);

function appIconSvg(cls: string, gradId: string): string {
  return `<svg class="${cls}" viewBox="0 0 1024 1024" aria-hidden="true" focusable="false">
    <defs>
      <linearGradient id="${gradId}" x1="128" y1="104" x2="896" y2="936" gradientUnits="userSpaceOnUse">
        <stop offset="0" stop-color="#2F6A59"/>
        <stop offset="1" stop-color="#0B2B24"/>
      </linearGradient>
    </defs>
    <rect x="96" y="96" width="832" height="832" rx="196" fill="url(#${gradId})"/>
    <g fill="none" stroke-width="84" stroke-linecap="round" stroke-linejoin="round">
      <path d="M260 650 H640" stroke="#F3ECDD"/>
      <path d="M640 566 L752 650 L640 734" stroke="#FF9F0A"/>
      <path d="M764 374 H384" stroke="#F3ECDD"/>
      <path d="M384 290 L272 374 L384 458" stroke="#F3ECDD"/>
    </g>
  </svg>`;
}

function groupTitle(kind: ConversionGroup["kind"]): string {
  const s = t();
  switch (kind) {
    case "video":
      return s.groupVideo;
    case "audio":
      return s.groupAudio;
    case "image":
      return s.groupImage;
    case "pdf":
      return s.groupPdf;
    default:
      return s.groupFiles;
  }
}

function fmtItemCount(n: number): string {
  const s = t();
  return `${n} ${n === 1 ? s.itemSingular : s.itemsCount}`;
}

let toastTimer: number | null = null;
function showToast(msg: string) {
  let el = document.getElementById("toast-live");
  if (!el) {
    el = document.createElement("div");
    el.id = "toast-live";
    el.className = "toast";
    el.setAttribute("role", "status");
    el.setAttribute("aria-live", "polite");
    document.body.appendChild(el);
  }
  el.textContent = msg;
  el.hidden = false;
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    if (el) el.hidden = true;
  }, 3500);
}

function esc(s: string | null | undefined): string {
  return (s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function fmtDur(secs: number | null): string {
  if (!secs || secs <= 0) return "";
  const m = Math.floor(secs / 60);
  const s = (secs % 60).toFixed(1).padStart(4, "0");
  return m > 0 ? `${m}m${s}s` : `${secs.toFixed(1)}s`;
}

function fmtTimestamp(iso: string): string {
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) return iso;
  try {
    return new Intl.DateTimeFormat(state.locale, {
      dateStyle: "medium",
      timeStyle: "short",
    }).format(dt);
  } catch {
    return dt.toLocaleString();
  }
}

function splitShellArgs(input: string): string[] | null {
  const args: string[] = [];
  let cur = "";
  let inSingle = false;
  let inDouble = false;
  let escaped = false;
  let started = false;
  for (const ch of input) {
    if (escaped) {
      cur += ch;
      escaped = false;
      started = true;
      continue;
    }
    if (inSingle) {
      if (ch === "'") inSingle = false;
      else cur += ch;
      continue;
    }
    if (inDouble) {
      if (ch === '"') inDouble = false;
      else if (ch === "\\") escaped = true;
      else cur += ch;
      continue;
    }
    if (ch === "\\") {
      escaped = true;
      started = true;
    } else if (ch === "'") {
      inSingle = true;
      started = true;
    } else if (ch === '"') {
      inDouble = true;
      started = true;
    } else if (/\s/.test(ch)) {
      if (started) {
        args.push(cur);
        cur = "";
        started = false;
      }
    } else {
      cur += ch;
      started = true;
    }
  }
  if (escaped || inSingle || inDouble) return null;
  if (started) args.push(cur);
  return args;
}

function compatiblePresets(kind: ConversionGroup["kind"]): Preset[] {
  return state.presets.filter(
    (p) => p.enabled && (p.compatible_inputs.length === 0 || p.compatible_inputs.includes(kind))
  );
}

async function handleAddPaths(paths: string[], targetGroupId?: string) {
  if (!paths.length) return;
  try {
    state.groups = await api.addFiles(paths, targetGroupId, state.dropToNewGroup && !targetGroupId);
    state.tab = "queue";
    render();
  } catch (e) {
    showToast(`${t().toastImportFailed}: ${String(e)}`);
  }
}

function renderTopbar(): string {
  const s = t();
  const hw = state.sys?.capabilities;
  const vtOk = hw && (hw.h264_videotoolbox || hw.hevc_videotoolbox);
  const atOk = hw?.aac_audiotoolbox;
  const hwBadge = state.sys?.startup_error
    ? `<span class="badge b-red hw-badge">${esc(s.hwMissing)}</span>`
    : vtOk
      ? `<span class="badge b-green hw-badge">${esc(s.hwVideoToolbox)}</span>`
      : atOk
        ? `<span class="badge b-blue hw-badge">${esc(s.hwAudioToolbox)}</span>`
        : `<span class="badge b-amber hw-badge">${esc(s.hwSoftware)}</span>`;

  const conc = state.sys?.max_concurrency ?? 4;
  const totalItems = state.groups.reduce((a, g) => a + g.items.length, 0);
  const tabs: [TabId, string][] = [
    ["queue", `${s.tabQueue} (${totalItems})`],
    ["tools", `${s.tabTools} (6)`],
    ["presets", `${s.tabPresets} (${state.presets.length})`],
    ["history", `${s.tabHistory} (${state.history.length})`],
  ];

  return `
    <header class="topbar">
      <div class="brand-row">
        ${appIconSvg("brand-mark", "tp-top-bg")}
        <span class="brand-title">${esc(s.appName)}</span>
        ${hwBadge}
      </div>
      <nav class="tabs" role="tablist" aria-label="${esc(s.labelNavigation)}">
        ${tabs
          .map(
            ([id, label]) =>
              `<button class="tab ${state.tab === id ? "active" : ""}" role="tab" id="tab-${id}" aria-selected="${state.tab === id ? "true" : "false"}" aria-controls="panel-${id}" data-tab="${id}">${esc(label)}</button>`
          )
          .join("")}
      </nav>
      <div class="toolbar-actions">
        <select id="locale-sel" aria-label="${esc(s.labelLanguage)}">
          ${LOCALES.map((l) => `<option value="${l.id}" ${l.id === state.locale ? "selected" : ""}>${esc(l.label)}</option>`).join("")}
        </select>
        <button class="btn" id="btn-settings" title="${esc(s.settingsBtn)} (${conc})" aria-label="${esc(s.settingsBtn)}">⚙</button>
        <button class="btn" id="btn-add-files">${esc(s.addFiles)}</button>
        <button class="btn primary" id="btn-start-all">${esc(s.convertAll)}</button>
        <button class="btn danger" id="btn-cancel-all">${esc(s.stopAll)}</button>
      </div>
    </header>
  `;
}

function renderGroupOptions(g: ConversionGroup): string {
  const s = t();
  const o = g.options;
  const destLabel = o.destination.type === "same_as_source" ? s.sameAsSource : o.destination.path;
  const isVideo = g.kind === "video";
  const isAudio = g.kind === "audio";
  const isImage = g.kind === "image";
  const isPdf = g.kind === "pdf";
  const hasSvg = isImage && g.items.some((it) => it.media.format_name === "svg");
  const showSpatial = isVideo || isImage;
  const showAudioGain = isVideo || isAudio;

  return `
    <div class="group-options-drawer" data-group-opts="${esc(g.id)}">
      ${
        showSpatial
          ? `
        <label class="field">
          ${esc(s.maxWidth)}
          <input type="number" min="0" max="16384" placeholder="${esc(s.keepOriginal)}" value="${o.max_width ?? ""}" data-opt="max_width" data-gid="${esc(g.id)}" />
        </label>
        <label class="field">
          ${esc(s.maxHeight)}
          <input type="number" min="0" max="16384" placeholder="${esc(s.keepOriginal)}" value="${o.max_height ?? ""}" data-opt="max_height" data-gid="${esc(g.id)}" />
        </label>
        <label class="field">
          ${esc(s.rotate)}
          <select data-opt="rotate" data-gid="${esc(g.id)}">
            ${(
              [
                ["none", s.rotNone],
                ["cw90", s.rotCw90],
                ["cw180", s.rotCw180],
                ["ccw90", s.rotCcw90],
              ] as [Rotate, string][]
            )
              .map(([v, l]) => `<option value="${v}" ${o.rotate === v ? "selected" : ""}>${esc(l)}</option>`)
              .join("")}
          </select>
        </label>
        <label class="field">
          ${esc(s.flip)}
          <select data-opt="flip" data-gid="${esc(g.id)}">
            ${(
              [
                ["none", s.flipNone],
                ["horizontal", s.flipH],
                ["vertical", s.flipV],
              ] as [Flip, string][]
            )
              .map(([v, l]) => `<option value="${v}" ${o.flip === v ? "selected" : ""}>${esc(l)}</option>`)
              .join("")}
          </select>
        </label>
      `
          : ""
      }
      ${
        showAudioGain
          ? `
        <label class="field">
          ${esc(s.volumeGain)} (${o.volume_db.toFixed(1)} dB)
          <input type="range" min="-20" max="20" step="0.5" value="${o.volume_db}" data-opt="volume_db" data-gid="${esc(g.id)}" />
        </label>
        <label class="field">
          ${esc(s.targetSize)}
          <input type="number" min="0" step="0.5" placeholder="${esc(s.autoPlaceholder)}" value="${o.target_size_mb ?? ""}" data-opt="target_size_mb" data-gid="${esc(g.id)}" />
        </label>
      `
          : ""
      }
      ${
        hasSvg
          ? `
        <label class="field">
          ${esc(s.svgScale)}
          <select data-opt="svg_scale" data-gid="${esc(g.id)}">
            ${[1, 2, 4]
              .map((sc) => `<option value="${sc}" ${Math.abs(o.svg_scale - sc) < 0.01 ? "selected" : ""}>${sc}×</option>`)
              .join("")}
          </select>
        </label>
      `
          : ""
      }
      ${
        isPdf
          ? `
        <label class="field">
          ${esc(s.pdfDpi)}
          <input type="number" min="72" max="600" step="10" value="${o.pdf_dpi}" data-opt="pdf_dpi" data-gid="${esc(g.id)}" />
        </label>
      `
          : ""
      }
      <div class="field">
        ${esc(s.outputFolder)}
        <div style="display:flex;gap:4px;">
          <button class="btn sm" data-pick-dest="${esc(g.id)}" title="${esc(destLabel)}">${esc(destLabel.length > 18 ? "..." + destLabel.slice(-15) : destLabel)}</button>
          ${o.destination.type === "directory" ? `<button class="btn sm" data-reset-dest="${esc(g.id)}">${esc(s.reset)}</button>` : ""}
        </div>
      </div>
      ${
        o.quality === "custom" && (isVideo || isAudio)
          ? `
        ${
          isVideo
            ? `
          <label class="field">
            ${esc(s.customVideoKbps)}
            <input type="number" min="100" placeholder="2500" value="${o.custom_quality?.video_bitrate_kbps ?? ""}" data-custom-q="video_bitrate_kbps" data-gid="${esc(g.id)}" />
          </label>
          <label class="field">
            ${esc(s.customCrf)}
            <input type="number" min="0" max="51" placeholder="23" value="${o.custom_quality?.crf ?? ""}" data-custom-q="crf" data-gid="${esc(g.id)}" />
          </label>
        `
            : ""
        }
        <label class="field">
          ${esc(s.customAudioKbps)}
          <input type="number" min="32" max="512" placeholder="192" value="${o.custom_quality?.audio_bitrate_kbps ?? ""}" data-custom-q="audio_bitrate_kbps" data-gid="${esc(g.id)}" />
        </label>
      `
          : ""
      }
      ${
        !isPdf
          ? `<label class="field inline"><input type="checkbox" ${o.stitch ? "checked" : ""} data-opt-bool="stitch" data-gid="${esc(g.id)}" /> ${esc(s.stitchOption)}</label>`
          : ""
      }
      ${
        showAudioGain
          ? `<label class="field inline"><input type="checkbox" ${o.prefer_hw_accel ? "checked" : ""} data-opt-bool="prefer_hw_accel" data-gid="${esc(g.id)}" /> ${esc(s.preferHw)}</label>`
          : ""
      }
      ${
        isImage
          ? `<label class="field inline"><input type="checkbox" ${o.white_background ? "checked" : ""} data-opt-bool="white_background" data-gid="${esc(g.id)}" /> ${esc(s.whiteBg)}</label>`
          : ""
      }
    </div>
  `;
}

function itemStatusBadgeInfo(it: QueueItem): { cls: string; text: string } {
  const s = t();
  switch (it.status) {
    case "pending":
      return { cls: "b-gray", text: s.statusPending };
    case "running":
      return {
        cls: "b-blue",
        text: `${it.progress.toFixed(0)}%${it.speed ? " · " + it.speed : ""}`,
      };
    case "completed":
      return { cls: "b-green", text: `${s.statusDone}${it.used_hw_accel ? " · HW" : ""}` };
    case "failed":
      return { cls: "b-red", text: s.statusFailed };
    case "cancelled":
      return { cls: "b-amber", text: s.statusCancelled };
  }
}

function renderItemCard(g: ConversionGroup, it: QueueItem): string {
  const s = t();
  const m = it.media;
  const metaParts = [
    fmtSize(m.size_bytes),
    m.width && m.height ? `${m.width}×${m.height}` : "",
    fmtDur(m.duration_secs),
    m.page_count ? `${m.page_count} ${s.pagesUnit}` : "",
    m.video_tracks[0]?.codec ?? m.audio_tracks[0]?.codec ?? (m.format_name === "svg" ? "SVG" : ""),
    m.external_subtitles.length ? `${s.extSubs}(${m.external_subtitles.length})` : "",
  ].filter(Boolean);

  const badge = itemStatusBadgeInfo(it);
  const pct = Math.min(100, Math.max(0, it.progress));
  const fillCls =
    it.status === "completed" ? "done" : it.status === "failed" ? "fail" : "";

  const ovTags = [
    it.overrides.crop ? "Crop" : "",
    it.overrides.trim ? "Trim" : "",
    it.overrides.subtitles.mode === "burn_in" ? s.burnSubTag : "",
  ].filter(Boolean);

  const editLabel =
    g.kind === "video"
      ? s.editItemBtn
      : g.kind === "audio"
        ? s.editAudioBtn
        : g.kind === "image"
          ? s.editImageBtn
          : null;

  return `
    <div class="item-card" data-item-card="${esc(it.id)}" data-gid="${esc(g.id)}">
      <div class="item-top">
        <div class="item-name">${esc(m.file_name)}</div>
        <span class="badge ${badge.cls}" data-item-badge>${esc(badge.text)}</span>
      </div>
      <div class="item-meta">${esc(metaParts.join(" · "))}${ovTags.length ? " · [" + esc(ovTags.join("/")) + "]" : ""}</div>
      <div class="progress-track" role="progressbar" aria-label="${esc(m.file_name)}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(pct)}" data-item-track>
        <div class="progress-fill ${fillCls}" data-item-bar style="width:${pct}%"></div>
      </div>
      ${it.error ? `<div style="color:var(--red);font-size:11.5px;overflow-wrap:anywhere;">${esc(it.error)}</div>` : ""}
      <div class="item-actions">
        ${
          editLabel
            ? `<button class="btn sm" data-edit-item="${esc(it.id)}" data-gid="${esc(g.id)}">${esc(editLabel)}</button>`
            : ""
        }
        ${
          it.status === "running"
            ? `<button class="btn sm danger" data-cancel-item="${esc(it.id)}">${esc(s.cancelBtn)}</button>`
            : ""
        }
        ${
          it.status === "completed"
            ? `<button class="btn sm" data-reconvert-item="${esc(it.id)}" data-gid="${esc(g.id)}">${esc(s.reconvertBtn)}</button>`
            : it.status === "failed" || it.status === "cancelled"
              ? `<button class="btn sm" data-reconvert-item="${esc(it.id)}" data-gid="${esc(g.id)}">${esc(s.retryBtn)}</button>`
              : ""
        }
        ${
          it.output_paths.length
            ? `<button class="btn sm" data-reveal="${esc(it.output_paths[0])}">${esc(s.showInFinder)}${it.output_paths.length > 1 ? ` (${it.output_paths.length})` : ""}</button>`
            : ""
        }
        <button class="btn sm" data-remove-item="${esc(it.id)}" data-gid="${esc(g.id)}">${esc(s.removeBtn)}</button>
      </div>
    </div>
  `;
}

function renderQueueTab(): string {
  const s = t();
  if (state.sys?.startup_error) {
    return `
      <div class="empty-dropzone">
        <h2>${esc(s.missingFfmpegTitle)}</h2>
        <p>${esc(state.sys.startup_error)}</p>
        <p>${esc(s.missingFfmpegHint)}</p>
      </div>
    `;
  }

  if (state.groups.length === 0) {
    return `
      <div class="empty-dropzone">
        ${appIconSvg("empty-brand-mark", "tp-empty-bg")}
        <h2>${esc(s.emptyTitle)}</h2>
        <p>${esc(s.emptyDesc)}</p>
        <button class="btn primary" id="empty-add-btn">${esc(s.emptyBtn)}</button>
      </div>
    `;
  }

  const bar = `
    <div class="subbar">
      <div style="display:flex;gap:10px;align-items:center;">
        <label class="field inline"><input type="checkbox" id="chk-new-group" ${state.dropToNewGroup ? "checked" : ""} /> ${esc(s.newGroupOnDrop)}</label>
        <button class="btn sm" id="btn-toggle-view">${esc(state.viewMode === "grid" ? s.switchToList : s.switchToGrid)}</button>
      </div>
      <button class="btn sm" id="btn-clear-finished">${esc(s.clearCompleted)}</button>
    </div>
  `;

  const groupsHtml = state.groups
    .map((g) => {
      const presets = compatiblePresets(g.kind);
      const isOpen = state.openOptionsGroupIds.has(g.id);
      return `
        <section class="group-card">
          <div class="group-header">
            <div style="display:flex;align-items:center;gap:8px;">
              <strong>${esc(groupTitle(g.kind))}</strong>
              <span class="badge b-gray">${esc(fmtItemCount(g.items.length))}</span>
              ${g.options.stitch ? `<span class="badge b-blue">${esc(s.stitchBadge)}</span>` : ""}
            </div>
            <div class="group-controls">
              <select data-group-preset="${esc(g.id)}" aria-label="${esc(s.labelPreset)}">
                ${presets
                  .map(
                    (p) =>
                      `<option value="${esc(p.id)}" ${p.id === g.preset_id ? "selected" : ""}>${esc(p.name)} (.${esc(p.extension)})</option>`
                  )
                  .join("")}
              </select>
              <select data-group-quality="${esc(g.id)}" aria-label="${esc(s.labelQuality)}">
                ${(
                  [
                    ["low", "Low"],
                    ["medium", "Medium"],
                    ["high", "High"],
                    ["ultra", "Ultra"],
                    ["custom", "Custom"],
                    ["copy", "Copy (Remux)"],
                  ] as [QualityTier, string][]
                )
                  .map(
                    ([v, l]) =>
                      `<option value="${v}" ${v === g.options.quality ? "selected" : ""}>${l}</option>`
                  )
                  .join("")}
              </select>
              <button class="btn sm" data-toggle-opts="${esc(g.id)}">${esc(s.optionsBtn)} ${isOpen ? "▴" : "▾"}</button>
              ${
                g.items.length > 0 && g.items.every((it) => it.status === "completed")
                  ? `<button class="btn sm primary" data-reconvert-group="${esc(g.id)}">${esc(s.reconvertGroup)}</button>`
                  : `<button class="btn sm primary" data-run-group="${esc(g.id)}">${esc(s.convertGroup)}</button>`
              }
              <button class="btn sm danger" data-del-group="${esc(g.id)}">${esc(s.removeGroup)}</button>
            </div>
          </div>
          ${isOpen ? renderGroupOptions(g) : ""}
          <div class="${state.viewMode === "grid" ? "items-grid" : "items-list"}">
            ${g.items.map((it) => renderItemCard(g, it)).join("")}
          </div>
        </section>
      `;
    })
    .join("");

  return bar + groupsHtml;
}

function renderToolsTab(): string {
  const s = t();
  const allTracks = state.toolTrackMedia
    ? [
        ...state.toolTrackMedia.video_tracks,
        ...state.toolTrackMedia.audio_tracks,
        ...state.toolTrackMedia.subtitle_tracks,
      ]
    : [];

  return `
    <div class="tools-grid">
      <div class="tool-card">
        <h3>${esc(s.tool1Title)}</h3>
        <p>${esc(s.tool1Desc)}</p>
        <button class="btn primary" id="tool-faststart-btn">${esc(s.tool1Btn)}</button>
        ${state.toolFaststartOut ? `<div class="tool-result">${esc(state.toolFaststartOut)}</div>` : ""}
      </div>

      <div class="tool-card">
        <h3>${esc(s.tool2Title)}</h3>
        <p>${esc(s.tool2Desc)}</p>
        <div style="display:flex;gap:6px;flex-wrap:wrap;">
          <button class="btn sm" id="tool-av-pick-img">${esc(s.pickImage)}</button>
          <button class="btn sm" id="tool-av-pick-aud">${esc(s.pickAudio)}</button>
          <button class="btn sm primary" id="tool-av-run">${esc(s.createMp4)}</button>
        </div>
        <div class="item-meta">${esc(s.pickImage)}: ${esc(state.toolAvImg || s.notSelected)} | ${esc(s.pickAudio)}: ${esc(state.toolAvAud || s.notSelected)}</div>
        ${state.toolAvOut ? `<div class="tool-result">${esc(state.toolAvOut)}</div>` : ""}
      </div>

      <div class="tool-card">
        <h3>${esc(s.tool3Title)}</h3>
        <p>${esc(s.tool3Desc)}</p>
        <div style="display:flex;gap:6px;align-items:center;flex-wrap:wrap;">
          <button class="btn sm" id="tool-v2i-pick">${esc(s.pickVideo)}</button>
          <input type="number" id="tool-v2i-fps" aria-label="${esc(s.labelFps)}" value="${esc(state.toolV2iFps)}" min="0.1" step="0.5" style="width:72px;" />
          <select id="tool-v2i-fmt" aria-label="${esc(s.labelFrameFormat)}">
            <option value="png" ${state.toolV2iFmt === "png" ? "selected" : ""}>PNG</option>
            <option value="jpg" ${state.toolV2iFmt === "jpg" ? "selected" : ""}>JPEG</option>
          </select>
          <button class="btn sm primary" id="tool-v2i-run">${esc(s.exportFrames)}</button>
        </div>
        <div class="item-meta">${esc(state.toolV2iInput || s.notSelected)}</div>
        ${state.toolV2iOut ? `<div class="tool-result">${esc(state.toolV2iOut)}</div>` : ""}
      </div>

      <div class="tool-card">
        <h3>${esc(s.tool4Title)}</h3>
        <p>${esc(s.tool4Desc)}</p>
        <button class="btn sm" id="tool-track-pick">${esc(s.pickProbeFile)}</button>
        ${
          allTracks.length
            ? `<div style="display:flex;flex-direction:column;gap:5px;">
                ${allTracks
                  .map(
                    (tr) => `
                  <div style="display:flex;justify-content:space-between;align-items:center;gap:6px;background:var(--surface-2);padding:5px 8px;border-radius:6px;">
                    <span class="item-meta">#${tr.index} [${esc(tr.stream_type)}] ${esc(tr.codec)} ${esc(tr.language ?? "")}</span>
                    <button class="btn sm primary" data-export-track="${tr.index}" data-stype="${esc(tr.stream_type)}" data-codec="${esc(tr.codec)}">${esc(s.exportBtn)}</button>
                  </div>`
                  )
                  .join("")}
              </div>`
            : ""
        }
        ${state.toolTrackOut ? `<div class="tool-result">${esc(state.toolTrackOut)}</div>` : ""}
      </div>

      <div class="tool-card">
        <h3>${esc(s.tool5Title)}</h3>
        <p>${esc(s.tool5Desc)}</p>
        <button class="btn sm" id="tool-multi-pick">${esc(s.pickSourceFile)}</button>
        <div class="item-meta">${esc(state.toolMultiInput || s.notSelected)}</div>
        <div class="multi-preset-list">
          ${state.presets
            .filter((p) => ["video", "audio", "animation", "image"].includes(p.kind))
            .map(
              (p) => `
            <label class="field inline" style="background:var(--surface-2);padding:3px 7px;border-radius:6px;">
              <input type="checkbox" data-tool-mp="${esc(p.id)}" ${state.toolMultiSelected.has(p.id) ? "checked" : ""} /> ${esc(p.name)}
            </label>`
            )
            .join("")}
        </div>
        <button class="btn primary" id="tool-multi-run">${esc(s.runMultiPreset)}</button>
        ${state.toolMultiOut ? `<div class="tool-result">${esc(state.toolMultiOut)}</div>` : ""}
      </div>

      <div class="tool-card">
        <h3>${esc(s.tool6Title)}</h3>
        <p>${esc(s.tool6Desc)}</p>
        <button class="btn sm" id="tool-meta-pick">${esc(s.pickReadTags)}</button>
        ${
          state.toolMeta
            ? `
          <div class="modal-grid" style="margin:0;">
            <label class="field">${esc(s.metaTitle)}<input type="text" id="meta-title" value="${esc(state.toolMeta.title)}" /></label>
            <label class="field">${esc(s.metaArtist)}<input type="text" id="meta-artist" value="${esc(state.toolMeta.artist)}" /></label>
            <label class="field">${esc(s.metaAlbum)}<input type="text" id="meta-album" value="${esc(state.toolMeta.album)}" /></label>
            <label class="field">${esc(s.metaYear)}<input type="number" id="meta-year" value="${state.toolMeta.year ?? ""}" /></label>
            <label class="field">${esc(s.metaGenre)}<input type="text" id="meta-genre" value="${esc(state.toolMeta.genre)}" /></label>
            <label class="field">${esc(s.metaTrack)}<input type="number" id="meta-track" value="${state.toolMeta.track ?? ""}" /></label>
          </div>
          <label class="field">${esc(s.metaComment)}<input type="text" id="meta-comment" value="${esc(state.toolMeta.comment)}" /></label>
          <div class="item-meta">${esc(s.metaCopyHint)}</div>
          <label class="field inline"><input type="checkbox" id="tool-meta-inplace" ${state.toolMetaInPlace ? "checked" : ""} /> ${esc(s.metaOverwriteOriginal)}</label>
          <button class="btn primary" id="tool-meta-save">${esc(s.saveMeta)} (${esc(state.toolMeta.backend)})</button>
        `
            : ""
        }
        ${state.toolMetaStatus ? `<div class="tool-result">${esc(state.toolMetaStatus)}</div>` : ""}
      </div>
    </div>
  `;
}

function renderPresetsTab(): string {
  const s = t();
  const d = state.customPresetDraft;
  return `
    <div class="tool-card" style="margin-bottom:16px;">
      <h3>${esc(s.newCustomPreset)}</h3>
      <div class="modal-grid" style="margin:0;">
        <label class="field">${esc(s.presetId)}<input type="text" id="cp-id" placeholder="my-720p-fast" value="${esc(d.id)}" /></label>
        <label class="field">${esc(s.presetName)}<input type="text" id="cp-name" placeholder="720p Fast" value="${esc(d.name)}" /></label>
        <label class="field">${esc(s.presetExt)}<input type="text" id="cp-ext" value="${esc(d.ext)}" /></label>
        <label class="field">${esc(s.presetDesc)}<input type="text" id="cp-desc" value="${esc(d.desc)}" /></label>
      </div>
      <label class="field">
        ${esc(s.presetArgs)}
        <input type="text" id="cp-args" value="${esc(d.args)}" />
      </label>
      <div><button class="btn primary" id="btn-save-custom-preset">${esc(s.savePreset)}</button></div>
    </div>
    <div class="preset-list">
      ${state.presets
        .map(
          (p) => `
        <div class="item-card">
          <div class="item-top">
            <strong>${esc(p.name)}</strong>
            <span class="badge ${p.builtin ? "b-gray" : "b-blue"}">${esc(p.builtin ? s.builtinBadge : s.customBadge)} · .${esc(p.extension)}</span>
          </div>
          <div style="font-size:12px;color:var(--muted);">${esc(p.description)}</div>
          <div class="item-meta">id: ${esc(p.id)} · kind: ${esc(p.kind)}</div>
          ${!p.builtin ? `<div><button class="btn sm danger" data-del-preset="${esc(p.id)}">${esc(s.deleteBtn)}</button></div>` : ""}
        </div>`
        )
        .join("")}
    </div>
  `;
}

function renderHistoryTab(): string {
  const s = t();
  return `
    <div class="subbar">
      <strong>${esc(s.recentHistory)} (${state.history.length})</strong>
      <button class="btn sm danger" id="btn-clear-history">${esc(s.clearHistory)}</button>
    </div>
    <div class="items-list" style="padding:0;">
      ${
        state.history.length === 0
          ? `<div style="color:var(--muted);padding:24px;text-align:center;">${esc(s.noHistory)}</div>`
          : state.history
              .map(
                (h) => `
            <div class="item-card">
              <div class="item-top">
                <div class="item-name">${esc(h.inputs.map((p) => p.split("/").pop()).join(", "))}</div>
                <span class="badge ${h.success ? "b-green" : "b-red"}">${esc(h.success ? s.successBadge : s.statusFailed)} · ${esc(h.preset_id)}</span>
              </div>
              <div class="item-meta">${esc(fmtTimestamp(h.timestamp))}${h.used_hw_accel ? " · HW Accel" : ""}${h.outputs.length > 1 ? ` · ${h.outputs.length}` : ""}</div>
              ${h.error ? `<div style="color:var(--red);font-size:12px;">${esc(h.error)}</div>` : ""}
              ${
                h.outputs.length
                  ? h.outputs_exist === false
                    ? `<div class="item-meta">${esc(s.outputMissing)}</div>`
                    : `<div><button class="btn sm" data-reveal="${esc(h.outputs[0])}">${esc(s.showInFinder)}${h.outputs.length > 1 ? ` (${h.outputs.length})` : ""}</button></div>`
                  : ""
              }
            </div>`
              )
              .join("")
      }
    </div>
  `;
}

function openItemEditModal(groupId: string, itemId: string) {
  const s = t();
  const g = state.groups.find((x) => x.id === groupId);
  const it = g?.items.find((x) => x.id === itemId);
  if (!g || !it) return;

  document.getElementById("item-edit-dialog")?.remove();

  const dlg = document.createElement("dialog");
  dlg.id = "item-edit-dialog";
  dlg.className = "modal";
  const c = it.overrides.crop;
  const tr = it.overrides.trim;
  const sub = it.overrides.subtitles;
  const showCrop = g.kind === "video" || g.kind === "image";
  const showTrim = g.kind === "video" || g.kind === "audio";
  const showSubs = g.kind === "video";
  dlg.innerHTML = `
    <h3>${esc(s.modalTitle)} · ${esc(it.media.file_name)}</h3>
    <div class="modal-grid">
      ${
        showCrop
          ? `
        <label class="field">${esc(s.cropX)}<input type="number" id="ed-cx" min="0" value="${c?.x ?? ""}" placeholder="${esc(s.cropPlaceholder)}" /></label>
        <label class="field">${esc(s.cropY)}<input type="number" id="ed-cy" min="0" value="${c?.y ?? ""}" /></label>
        <label class="field">${esc(s.cropW)}<input type="number" id="ed-cw" min="0" value="${c?.width ?? ""}" /></label>
        <label class="field">${esc(s.cropH)}<input type="number" id="ed-ch" min="0" value="${c?.height ?? ""}" /></label>
      `
          : ""
      }
      ${
        showTrim
          ? `
        <label class="field">${esc(s.trimStart)}<input type="number" id="ed-ts" min="0" step="0.1" value="${tr?.start_secs ?? ""}" placeholder="0" /></label>
        <label class="field">${esc(s.trimEnd)}<input type="number" id="ed-te" min="0" step="0.1" value="${tr?.end_secs ?? ""}" placeholder="${esc(s.trimEndPlaceholder)}" /></label>
      `
          : ""
      }
      ${
        showSubs
          ? `
        <label class="field">
          ${esc(s.subMode)}
          <select id="ed-sub-mode">
            <option value="auto_soft" ${sub.mode === "auto_soft" ? "selected" : ""}>${esc(s.subAutoSoft)}</option>
            <option value="burn_in" ${sub.mode === "burn_in" ? "selected" : ""}>${esc(s.subBurnIn)}</option>
            <option value="disable" ${sub.mode === "disable" ? "selected" : ""}>${esc(s.subDisable)}</option>
          </select>
        </label>
        <label class="field">${esc(s.subLang)}<input type="text" id="ed-sub-lang" value="${esc(sub.language)}" placeholder="eng / zho" /></label>
      `
          : ""
      }
    </div>
    ${
      showSubs
        ? `
      <label class="field">
        ${esc(s.subPath)}
        <div style="display:flex;gap:6px;">
          <input type="text" id="ed-sub-path" value="${esc(sub.external_path ?? it.media.external_subtitles[0]?.path ?? "")}" />
          <button type="button" class="btn sm" id="ed-pick-sub">${esc(s.browse)}</button>
        </div>
      </label>
    `
        : ""
    }
    ${
      showSubs && it.media.audio_tracks.length > 1
        ? `<label class="field" style="margin-top:8px;">${esc(s.audioTrack)}
            <select id="ed-aud">
              <option value="">${esc(s.defaultAudioTrack)}</option>
              ${it.media.audio_tracks
                .map(
                  (a) =>
                    `<option value="${a.index}" ${it.overrides.audio_track === a.index ? "selected" : ""}>#${a.index} ${esc(a.codec)} ${esc(a.language ?? "")}</option>`
                )
                .join("")}
            </select>
          </label>`
        : ""
    }
    <div class="modal-footer">
      <button type="button" class="btn" id="ed-cancel">${esc(s.cancelBtn)}</button>
      <button type="button" class="btn primary" id="ed-save">${esc(s.apply)}</button>
    </div>
  `;
  document.body.appendChild(dlg);
  dlg.showModal();

  dlg.querySelector("#ed-pick-sub")?.addEventListener("click", async () => {
    const picked = await api.pickFiles(false, [{ name: "Subtitles", extensions: ["srt", "ass", "ssa", "vtt"] }]);
    if (picked[0]) {
      const inp = dlg.querySelector("#ed-sub-path") as HTMLInputElement | null;
      if (inp) inp.value = picked[0];
    }
  });
  dlg.querySelector("#ed-cancel")?.addEventListener("click", () => dlg.close());
  dlg.querySelector("#ed-save")?.addEventListener("click", async () => {
    const num = (id: string) => {
      const v = (dlg.querySelector(id) as HTMLInputElement | null)?.value.trim();
      return v ? Number(v) : null;
    };
    const cw = showCrop ? num("#ed-cw") : null;
    const ch = showCrop ? num("#ed-ch") : null;
    const crop = cw && ch ? { x: num("#ed-cx") ?? 0, y: num("#ed-cy") ?? 0, width: cw, height: ch } : null;
    const ts = showTrim ? num("#ed-ts") : null;
    const te = showTrim ? num("#ed-te") : null;
    const trim = ts !== null || te !== null ? { start_secs: ts ?? 0, end_secs: te } : null;
    const subPath = showSubs
      ? (dlg.querySelector("#ed-sub-path") as HTMLInputElement | null)?.value.trim() || null
      : sub.external_path;
    const subLang = showSubs
      ? (dlg.querySelector("#ed-sub-lang") as HTMLInputElement | null)?.value.trim() || null
      : sub.language;
    const subMode = showSubs
      ? (((dlg.querySelector("#ed-sub-mode") as HTMLSelectElement | null)?.value as SubtitleMode) ?? sub.mode)
      : sub.mode;
    const audVal = (dlg.querySelector("#ed-aud") as HTMLSelectElement | null)?.value;

    try {
      const updated = await api.updateItemOverrides(groupId, itemId, {
        crop,
        trim,
        subtitles: { mode: subMode, track_index: null, external_path: subPath, language: subLang },
        audio_track: audVal ? Number(audVal) : null,
      });
      const idx = g.items.findIndex((x) => x.id === itemId);
      if (idx >= 0) g.items[idx] = updated;
      dlg.close();
      render();
      showToast(t().toastOverridesSaved);
    } catch (e) {
      showToast(`${t().toastUpdateFailed}: ${String(e)}`);
    }
  });
}

function bindItemCardEvents(root: ParentNode) {
  root.querySelectorAll<HTMLButtonElement>("[data-edit-item]").forEach((btn) => {
    btn.onclick = () => openItemEditModal(btn.dataset.gid!, btn.dataset.editItem!);
  });
  root.querySelectorAll<HTMLButtonElement>("[data-cancel-item]").forEach((btn) => {
    btn.onclick = async () => {
      await api.cancelItem(btn.dataset.cancelItem!);
    };
  });
  root.querySelectorAll<HTMLButtonElement>("[data-reconvert-item]").forEach((btn) => {
    btn.onclick = async () => {
      try {
        state.groups = await api.reconvertItem(btn.dataset.gid!, btn.dataset.reconvertItem!);
        showToast(t().toastQueueStarted);
        render();
      } catch (e) {
        showToast(`${t().toastUpdateFailed}: ${String(e)}`);
      }
    };
  });
  root.querySelectorAll<HTMLButtonElement>("[data-remove-item]").forEach((btn) => {
    btn.onclick = async () => {
      state.groups = await api.removeItem(btn.dataset.gid!, btn.dataset.removeItem!);
      render();
    };
  });
  root.querySelectorAll<HTMLButtonElement>("[data-reveal]").forEach((btn) => {
    btn.onclick = () => api.revealInFinder(btn.dataset.reveal!);
  });
}

function patchCardElement(g: ConversionGroup, it: QueueItem) {
  const existing = document.querySelector<HTMLElement>(
    `[data-item-card="${CSS.escape(it.id)}"]`
  );
  if (!existing) return;
  const tpl = document.createElement("template");
  tpl.innerHTML = renderItemCard(g, it).trim();
  const nextEl = tpl.content.firstElementChild as HTMLElement | null;
  if (!nextEl) return;
  existing.replaceWith(nextEl);
  bindItemCardEvents(nextEl);
}

function patchItemProgress(ev: ProgressEvent) {
  const g = state.groups.find((x) => x.id === ev.group_id);
  const it = g?.items.find((x) => x.id === ev.item_id);
  if (!g || !it) return;

  const prevStatus = it.status;
  it.status = ev.status;
  it.progress = ev.percent;
  it.speed = ev.speed;
  it.eta_secs = ev.eta_secs;
  if (ev.output_paths.length) it.output_paths = ev.output_paths;
  it.used_hw_accel = ev.used_hw_accel;
  if (ev.status === "failed" || ev.status === "cancelled") it.error = ev.message;
  else if (ev.status === "running") it.error = null;

  // Never disturb inputs or other tabs during active conversion ticks.
  if (state.tab !== "queue") return;

  const card = document.querySelector<HTMLElement>(
    `[data-item-card="${CSS.escape(it.id)}"]`
  );
  if (!card) return;

  if (prevStatus === "running" && ev.status === "running") {
    const pct = Math.min(100, Math.max(0, it.progress));
    const badgeEl = card.querySelector<HTMLElement>("[data-item-badge]");
    if (badgeEl) {
      const info = itemStatusBadgeInfo(it);
      badgeEl.className = `badge ${info.cls}`;
      badgeEl.textContent = info.text;
    }
    const barEl = card.querySelector<HTMLElement>("[data-item-bar]");
    if (barEl) barEl.style.width = `${pct}%`;
    const trackEl = card.querySelector<HTMLElement>("[data-item-track]");
    if (trackEl) trackEl.setAttribute("aria-valuenow", String(Math.round(pct)));
  } else {
    patchCardElement(g, it);
  }
}

function openCloseConfirmDialog(activeCount: number) {
  const s = t();
  document.getElementById("close-confirm-dialog")?.remove();
  const dlg = document.createElement("dialog");
  dlg.id = "close-confirm-dialog";
  dlg.className = "modal";
  dlg.innerHTML = `
    <h3>${esc(s.closeConfirmTitle)} (${activeCount})</h3>
    <p style="margin:0 0 12px;color:var(--muted);">${esc(s.closeConfirmBody)}</p>
    <div class="modal-footer">
      <button type="button" class="btn" id="close-keep-btn">${esc(s.closeKeepRunning)}</button>
      <button type="button" class="btn danger" id="close-stop-btn">${esc(s.closeStopAndQuit)}</button>
    </div>
  `;
  document.body.appendChild(dlg);
  dlg.showModal();

  dlg.querySelector("#close-keep-btn")?.addEventListener("click", () => {
    dlg.close();
    dlg.remove();
  });
  dlg.querySelector("#close-stop-btn")?.addEventListener("click", async () => {
    const stopBtn = dlg.querySelector<HTMLButtonElement>("#close-stop-btn");
    if (stopBtn) {
      stopBtn.disabled = true;
      stopBtn.textContent = s.working;
    }
    try {
      await api.cancelAndClose();
    } catch (e) {
      dlg.close();
      dlg.remove();
      showToast(String(e));
    }
  });
}

function openSettingsModal() {
  const s = t();
  const cfg: AppSettings = state.settings ?? {
    max_concurrency: state.sys?.max_concurrency ?? 4,
    default_output_dir: null,
    ffmpeg_path: null,
    ffprobe_path: null,
    rsvg_convert_path: null,
  };
  document.getElementById("settings-dialog")?.remove();
  const dlg = document.createElement("dialog");
  dlg.id = "settings-dialog";
  dlg.className = "modal";
  dlg.innerHTML = `
    <h3>${esc(s.settingsTitle)}</h3>
    <div style="display:flex;flex-direction:column;gap:10px;">
      <label class="field">
        ${esc(s.concurrency)}
        <select id="set-conc">
          ${[1, 2, 3, 4, 6, 8].map((n) => `<option value="${n}" ${n === cfg.max_concurrency ? "selected" : ""}>${n}</option>`).join("")}
        </select>
      </label>
      <label class="field">
        ${esc(s.settingsDefaultOut)}
        <div style="display:flex;gap:6px;">
          <input type="text" id="set-out-dir" value="${esc(cfg.default_output_dir ?? "")}" placeholder="${esc(s.sameAsSource)}" />
          <button type="button" class="btn sm" id="set-pick-dir">${esc(s.browse)}</button>
          <button type="button" class="btn sm" id="set-clear-dir">${esc(s.reset)}</button>
        </div>
      </label>
      <label class="field">
        ${esc(s.settingsFfmpegPath)}
        <input type="text" id="set-ffmpeg" value="${esc(cfg.ffmpeg_path ?? "")}" placeholder="${esc(s.settingsPathPlaceholder)}" />
      </label>
      <label class="field">
        ${esc(s.settingsRsvgPath)}
        <input type="text" id="set-rsvg" value="${esc(cfg.rsvg_convert_path ?? "")}" placeholder="${esc(s.settingsPathPlaceholder)}" />
      </label>
      <div class="item-meta">${esc(s.settingsRestartHint)}</div>
    </div>
    <div class="modal-footer">
      <button type="button" class="btn" id="set-cancel">${esc(s.cancelBtn)}</button>
      <button type="button" class="btn primary" id="set-save">${esc(s.apply)}</button>
    </div>
  `;
  document.body.appendChild(dlg);
  dlg.showModal();

  dlg.querySelector("#set-pick-dir")?.addEventListener("click", async () => {
    const picked = await api.pickDirectory();
    if (picked) (dlg.querySelector("#set-out-dir") as HTMLInputElement).value = picked;
  });
  dlg.querySelector("#set-clear-dir")?.addEventListener("click", () => {
    (dlg.querySelector("#set-out-dir") as HTMLInputElement).value = "";
  });
  dlg.querySelector("#set-cancel")?.addEventListener("click", () => {
    dlg.close();
    dlg.remove();
  });
  dlg.querySelector("#set-save")?.addEventListener("click", async () => {
    const clean = (sel: string) => (dlg.querySelector(sel) as HTMLInputElement).value.trim() || null;
    const next: AppSettings = {
      max_concurrency: Number((dlg.querySelector("#set-conc") as HTMLSelectElement).value || 4),
      default_output_dir: clean("#set-out-dir"),
      ffmpeg_path: clean("#set-ffmpeg"),
      ffprobe_path: cfg.ffprobe_path,
      rsvg_convert_path: clean("#set-rsvg"),
    };
    try {
      const saved = await api.saveSettings(next);
      state.settings = saved;
      if (state.sys) state.sys.max_concurrency = saved.max_concurrency;
      dlg.close();
      dlg.remove();
      render();
      showToast(t().settingsSaved);
    } catch (e) {
      showToast(`${t().toastUpdateFailed}: ${String(e)}`);
    }
  });
}

function bindEvents() {
  const s = t();

  const locSel = document.getElementById("locale-sel") as HTMLSelectElement | null;
  if (locSel) {
    locSel.onchange = () => {
      state.locale = locSel.value as Locale;
      saveLocale(state.locale);
      document.documentElement.lang = state.locale;
      render();
    };
  }

  const tabButtons = Array.from(document.querySelectorAll<HTMLButtonElement>("[data-tab]"));
  tabButtons.forEach((btn, idx) => {
    btn.onclick = async () => {
      state.tab = btn.dataset.tab as TabId;
      if (state.tab === "history") {
        state.history = await api.listHistory(100);
      }
      render();
    };
    btn.onkeydown = (e) => {
      if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault();
        const nextIdx = (idx + (e.key === "ArrowRight" ? 1 : tabButtons.length - 1)) % tabButtons.length;
        tabButtons[nextIdx]?.focus();
        tabButtons[nextIdx]?.click();
      }
    };
  });

  const concSel = document.getElementById("concurrency-sel") as HTMLSelectElement | null;
  if (concSel) {
    concSel.onchange = async () => {
      const val = await api.setMaxConcurrency(Number(concSel.value));
      if (state.sys) state.sys.max_concurrency = val;
      showToast(`${s.toastConcurrencySet} ${val}`);
    };
  }

  const pickAndAdd = async () => {
    const paths = await api.pickFiles(true);
    await handleAddPaths(paths);
  };
  document.getElementById("btn-settings")?.addEventListener("click", () => openSettingsModal());
  document.getElementById("btn-add-files")?.addEventListener("click", pickAndAdd);
  document.getElementById("empty-add-btn")?.addEventListener("click", pickAndAdd);

  document.getElementById("btn-start-all")?.addEventListener("click", async () => {
    await api.startQueue();
    showToast(s.toastQueueStarted);
  });
  document.getElementById("btn-cancel-all")?.addEventListener("click", async () => {
    await api.cancelAll();
    showToast(s.toastStopRequested);
  });
  document.getElementById("btn-clear-finished")?.addEventListener("click", async () => {
    state.groups = await api.clearFinished();
    render();
  });
  document.getElementById("btn-toggle-view")?.addEventListener("click", () => {
    state.viewMode = state.viewMode === "grid" ? "list" : "grid";
    render();
  });
  const chkNew = document.getElementById("chk-new-group") as HTMLInputElement | null;
  if (chkNew) chkNew.onchange = () => (state.dropToNewGroup = chkNew.checked);

  document.querySelectorAll<HTMLSelectElement>("[data-group-preset]").forEach((sel) => {
    sel.onchange = async () => {
      const gid = sel.dataset.groupPreset!;
      const updated = await api.updateGroup(gid, { presetId: sel.value });
      replaceGroup(updated);
      render();
    };
  });
  document.querySelectorAll<HTMLSelectElement>("[data-group-quality]").forEach((sel) => {
    sel.onchange = async () => {
      const gid = sel.dataset.groupQuality!;
      const g = state.groups.find((x) => x.id === gid);
      if (!g) return;
      const updated = await api.updateGroup(gid, {
        options: { ...g.options, quality: sel.value as QualityTier },
      });
      replaceGroup(updated);
      render();
    };
  });
  document.querySelectorAll<HTMLButtonElement>("[data-toggle-opts]").forEach((btn) => {
    btn.onclick = () => {
      const gid = btn.dataset.toggleOpts!;
      if (state.openOptionsGroupIds.has(gid)) state.openOptionsGroupIds.delete(gid);
      else state.openOptionsGroupIds.add(gid);
      render();
    };
  });
  document.querySelectorAll<HTMLButtonElement>("[data-run-group]").forEach((btn) => {
    btn.onclick = async () => {
      await api.startQueue(btn.dataset.runGroup!);
      showToast(s.toastGroupStarted);
    };
  });
  document.querySelectorAll<HTMLButtonElement>("[data-reconvert-group]").forEach((btn) => {
    btn.onclick = async () => {
      try {
        state.groups = await api.reconvertGroup(btn.dataset.reconvertGroup!);
        showToast(s.toastGroupStarted);
        render();
      } catch (e) {
        showToast(`${s.toastUpdateFailed}: ${String(e)}`);
      }
    };
  });
  document.querySelectorAll<HTMLButtonElement>("[data-del-group]").forEach((btn) => {
    btn.onclick = async () => {
      state.groups = await api.removeGroup(btn.dataset.delGroup!);
      render();
    };
  });

  document.querySelectorAll<HTMLInputElement | HTMLSelectElement>("[data-opt]").forEach((el) => {
    el.onchange = async () => {
      const gid = el.dataset.gid!;
      const key = el.dataset.opt as keyof GroupOptions;
      const g = state.groups.find((x) => x.id === gid);
      if (!g) return;
      const opts: GroupOptions = { ...g.options };
      const raw = el.value.trim();
      if (key === "max_width" || key === "max_height") opts[key] = raw ? Number(raw) : null;
      else if (key === "target_size_mb") opts.target_size_mb = raw ? Number(raw) : null;
      else if (key === "volume_db") opts.volume_db = Number(raw || 0);
      else if (key === "pdf_dpi") opts.pdf_dpi = Number(raw || 150);
      else if (key === "svg_scale") opts.svg_scale = Number(raw || 2);
      else if (key === "rotate") opts.rotate = raw as Rotate;
      else if (key === "flip") opts.flip = raw as Flip;
      replaceGroup(await api.updateGroup(gid, { options: opts }));
      render();
    };
  });

  document.querySelectorAll<HTMLInputElement>("[data-opt-bool]").forEach((el) => {
    el.onchange = async () => {
      const gid = el.dataset.gid!;
      const key = el.dataset.optBool as "stitch" | "prefer_hw_accel" | "white_background";
      const g = state.groups.find((x) => x.id === gid);
      if (!g) return;
      const opts = { ...g.options, [key]: el.checked };
      replaceGroup(await api.updateGroup(gid, { options: opts }));
      render();
    };
  });

  document.querySelectorAll<HTMLInputElement>("[data-custom-q]").forEach((el) => {
    el.onchange = async () => {
      const gid = el.dataset.gid!;
      const key = el.dataset.customQ as "video_bitrate_kbps" | "crf" | "audio_bitrate_kbps";
      const g = state.groups.find((x) => x.id === gid);
      if (!g) return;
      const base = g.options.custom_quality ?? {
        video_bitrate_kbps: null,
        video_max_bitrate_kbps: null,
        crf: null,
        cq: null,
        fps: null,
        audio_bitrate_kbps: null,
        audio_sample_rate: null,
        audio_channels: null,
      };
      const val = el.value.trim() ? Number(el.value.trim()) : null;
      const opts: GroupOptions = { ...g.options, custom_quality: { ...base, [key]: val } };
      replaceGroup(await api.updateGroup(gid, { options: opts }));
    };
  });

  document.querySelectorAll<HTMLButtonElement>("[data-pick-dest]").forEach((btn) => {
    btn.onclick = async () => {
      const gid = btn.dataset.pickDest!;
      const dir = await api.pickDirectory();
      const g = state.groups.find((x) => x.id === gid);
      if (!dir || !g) return;
      replaceGroup(
        await api.updateGroup(gid, {
          options: { ...g.options, destination: { type: "directory", path: dir } },
        })
      );
      render();
    };
  });
  document.querySelectorAll<HTMLButtonElement>("[data-reset-dest]").forEach((btn) => {
    btn.onclick = async () => {
      const gid = btn.dataset.resetDest!;
      const g = state.groups.find((x) => x.id === gid);
      if (!g) return;
      replaceGroup(
        await api.updateGroup(gid, {
          options: { ...g.options, destination: { type: "same_as_source" } },
        })
      );
      render();
    };
  });

  bindItemCardEvents(document);

  // Tools bindings
  document.getElementById("tool-faststart-btn")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false, [{ name: "MP4", extensions: ["mp4", "m4v", "mov"] }]);
    if (!f) return;
    try {
      const out = await api.mp4Faststart(f);
      state.toolFaststartOut = `✓ ${out}`;
      render();
    } catch (e) {
      state.toolFaststartOut = `✗ ${String(e)}`;
      render();
    }
  });

  document.getElementById("tool-av-pick-img")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false, [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "heic"] }]);
    if (f) { state.toolAvImg = f; render(); }
  });
  document.getElementById("tool-av-pick-aud")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false, [{ name: "Audio", extensions: ["mp3", "m4a", "wav", "flac", "aac", "ogg"] }]);
    if (f) { state.toolAvAud = f; render(); }
  });
  document.getElementById("tool-av-run")?.addEventListener("click", async () => {
    if (!state.toolAvImg || !state.toolAvAud) return showToast(s.toastNeedImgAud);
    try {
      state.toolAvOut = s.working;
      render();
      const out = await api.audioImageToVideo(state.toolAvImg, state.toolAvAud);
      state.toolAvOut = `✓ ${out}`;
      render();
    } catch (e) {
      state.toolAvOut = `✗ ${String(e)}`;
      render();
    }
  });

  document.getElementById("tool-v2i-pick")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false, [{ name: "Video", extensions: ["mp4", "mov", "mkv", "webm"] }]);
    if (f) { state.toolV2iInput = f; render(); }
  });
  const v2iFpsEl = document.getElementById("tool-v2i-fps") as HTMLInputElement | null;
  if (v2iFpsEl) v2iFpsEl.oninput = () => (state.toolV2iFps = v2iFpsEl.value);
  const v2iFmtEl = document.getElementById("tool-v2i-fmt") as HTMLSelectElement | null;
  if (v2iFmtEl) v2iFmtEl.onchange = () => (state.toolV2iFmt = v2iFmtEl.value);
  document.getElementById("tool-v2i-run")?.addEventListener("click", async () => {
    if (!state.toolV2iInput) return showToast(s.toastNeedVideo);
    const fps = Number(state.toolV2iFps || 1);
    const fmt = state.toolV2iFmt || "png";
    try {
      state.toolV2iOut = s.working;
      render();
      const files = await api.videoToImages(state.toolV2iInput, fps, fmt);
      state.toolV2iOut = `✓ ${files.length} -> ${files[0] ?? ""}`;
      render();
    } catch (e) {
      state.toolV2iOut = `✗ ${String(e)}`;
      render();
    }
  });

  document.getElementById("tool-track-pick")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false);
    if (!f) return;
    try {
      state.toolTrackMedia = await api.probeSingleFile(f);
      state.toolTrackOut = "";
      render();
    } catch (e) {
      state.toolTrackOut = `✗ ${String(e)}`;
      render();
    }
  });
  document.querySelectorAll<HTMLButtonElement>("[data-export-track]").forEach((btn) => {
    btn.onclick = async () => {
      if (!state.toolTrackMedia) return;
      try {
        const out = await api.exportTrack(
          state.toolTrackMedia.path,
          Number(btn.dataset.exportTrack),
          btn.dataset.stype!,
          btn.dataset.codec!
        );
        state.toolTrackOut = `✓ ${out}`;
        render();
      } catch (e) {
        state.toolTrackOut = `✗ ${String(e)}`;
        render();
      }
    };
  });

  document.getElementById("tool-multi-pick")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false);
    if (f) { state.toolMultiInput = f; render(); }
  });
  document.querySelectorAll<HTMLInputElement>("[data-tool-mp]").forEach((chk) => {
    chk.onchange = () => {
      const id = chk.dataset.toolMp!;
      if (chk.checked) state.toolMultiSelected.add(id);
      else state.toolMultiSelected.delete(id);
    };
  });
  document.getElementById("tool-multi-run")?.addEventListener("click", async () => {
    if (!state.toolMultiInput || state.toolMultiSelected.size === 0) {
      return showToast(s.toastNeedMulti);
    }
    try {
      state.toolMultiOut = s.working;
      render();
      const res = await api.multiPreset(state.toolMultiInput, Array.from(state.toolMultiSelected));
      state.toolMultiOut = res
        .map((r) => `${r.success ? "✓" : "✗"} ${r.preset_id}: ${r.output_path ?? r.error}`)
        .join("\n");
      render();
    } catch (e) {
      state.toolMultiOut = `✗ ${String(e)}`;
      render();
    }
  });

  document.getElementById("tool-meta-pick")?.addEventListener("click", async () => {
    const [f] = await api.pickFiles(false);
    if (!f) return;
    try {
      state.toolMeta = await api.readMetadata(f);
      state.toolMetaStatus = `✓ (${state.toolMeta.backend})`;
      render();
    } catch (e) {
      state.toolMetaStatus = `✗ ${String(e)}`;
      render();
    }
  });
  const metaInPlaceEl = document.getElementById("tool-meta-inplace") as HTMLInputElement | null;
  if (metaInPlaceEl) metaInPlaceEl.onchange = () => (state.toolMetaInPlace = metaInPlaceEl.checked);
  document.getElementById("tool-meta-save")?.addEventListener("click", async () => {
    if (!state.toolMeta) return;
    const val = (id: string) => (document.getElementById(id) as HTMLInputElement).value;
    const num = (id: string) => {
      const v = val(id).trim();
      return v ? Number(v) : null;
    };
    try {
      state.toolMeta = await api.writeMetadata(
        state.toolMeta.path,
        {
          title: val("meta-title"),
          artist: val("meta-artist"),
          album: val("meta-album"),
          year: num("meta-year"),
          genre: val("meta-genre"),
          track: num("meta-track"),
          comment: val("meta-comment"),
        },
        state.toolMetaInPlace
      );
      state.toolMetaStatus = `✓ ${state.toolMeta.path} (${state.toolMeta.backend})`;
      render();
    } catch (e) {
      state.toolMetaStatus = `✗ ${String(e)}`;
      render();
    }
  });

  // Custom presets draft sync & save
  const bindDraft = (id: string, key: keyof CustomPresetDraft) => {
    const el = document.getElementById(id) as HTMLInputElement | null;
    if (el) el.oninput = () => (state.customPresetDraft[key] = el.value);
  };
  bindDraft("cp-id", "id");
  bindDraft("cp-name", "name");
  bindDraft("cp-ext", "ext");
  bindDraft("cp-desc", "desc");
  bindDraft("cp-args", "args");

  document.getElementById("btn-save-custom-preset")?.addEventListener("click", async () => {
    const id = state.customPresetDraft.id.trim();
    const name = state.customPresetDraft.name.trim();
    const ext = state.customPresetDraft.ext.trim();
    const description = state.customPresetDraft.desc.trim();
    const argsRaw = state.customPresetDraft.args.trim();
    if (!id || !name || !ext) return showToast(s.toastNeedPresetFields);
    const parsedArgs = argsRaw ? splitShellArgs(argsRaw) : [];
    if (parsedArgs === null) return showToast(s.toastInvalidArgs);
    const custom_args = parsedArgs;
    try {
      state.presets = await api.upsertCustomPreset({
        id,
        name,
        description,
        kind: "custom_ffmpeg",
        extension: ext.replace(/^\./, ""),
        container: ext.replace(/^\./, ""),
        video_codec: null,
        video_tag: null,
        audio_codec: null,
        faststart: false,
        default_quality: "medium",
        custom_quality: null,
        custom_args,
        builtin: false,
        enabled: true,
        compatible_inputs: [],
      });
      state.customPresetDraft = {
        id: "",
        name: "",
        ext: "mp4",
        desc: "",
        args: DEFAULT_CUSTOM_PRESET_ARGS,
      };
      render();
      showToast(s.toastPresetSaved);
    } catch (e) {
      showToast(`${s.toastUpdateFailed}: ${String(e)}`);
    }
  });
  document.querySelectorAll<HTMLButtonElement>("[data-del-preset]").forEach((btn) => {
    btn.onclick = async () => {
      state.presets = await api.deleteCustomPreset(btn.dataset.delPreset!);
      render();
      showToast(s.toastPresetDeleted);
    };
  });

  // History
  document.getElementById("btn-clear-history")?.addEventListener("click", async () => {
    await api.clearHistory();
    state.history = [];
    render();
  });
}

function replaceGroup(updated: ConversionGroup) {
  const idx = state.groups.findIndex((g) => g.id === updated.id);
  if (idx >= 0) state.groups[idx] = updated;
}

function render() {
  const s = t();
  const app = document.getElementById("app")!;
  const body =
    state.tab === "queue"
      ? renderQueueTab()
      : state.tab === "tools"
        ? renderToolsTab()
        : state.tab === "presets"
          ? renderPresetsTab()
          : renderHistoryTab();

  const hw = state.sys?.capabilities;
  const hwLabel = state.sys?.startup_error
    ? s.hwMissing
    : hw && (hw.h264_videotoolbox || hw.hevc_videotoolbox)
      ? s.hwVideoToolbox
      : hw?.aac_audiotoolbox
        ? s.hwAudioToolbox
        : s.hwSoftware;
  const rsvgBadge = state.sys?.capabilities.rsvg_version
    ? `librsvg: ${state.sys.capabilities.rsvg_version}`
    : "librsvg: missing";
  const conc = state.sys?.max_concurrency ?? 4;

  app.innerHTML = `
    <div class="shell">
      ${renderTopbar()}
      <main class="content" role="tabpanel" id="panel-${state.tab}" aria-labelledby="tab-${state.tab}">${body}</main>
      <footer class="trust-footer">
        <span>${esc(s.trustFooter)}</span>
        <span>${esc(hwLabel)} · ${esc(s.concurrency)}: ${conc} · ${esc(rsvgBadge)}</span>
      </footer>
    </div>
    <div class="drop-overlay" id="drop-overlay">
      <div class="drop-overlay-box">
        <h2 style="margin:0 0 6px;">${esc(s.dropOverlayTitle)}</h2>
        <div style="color:var(--muted);">${esc(s.dropOverlayDesc)}</div>
      </div>
    </div>
  `;
  bindEvents();
}

function sameQueueStructure(a: ConversionGroup[], b: ConversionGroup[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i].id !== b[i].id || a[i].items.length !== b[i].items.length) return false;
    for (let j = 0; j < a[i].items.length; j++) {
      if (a[i].items[j].id !== b[i].items[j].id) return false;
    }
  }
  return true;
}

async function bootstrap() {
  document.documentElement.lang = state.locale;
  const [sys, settings, presets, groups, history] = await Promise.all([
    api.getSystemInfo(),
    api.getSettings(),
    api.listPresets(),
    api.listGroups(),
    api.listHistory(100),
  ]);
  state.sys = sys;
  state.settings = settings;
  state.presets = presets;
  state.groups = groups;
  state.history = history;
  render();

  await api.onProgress((ev) => patchItemProgress(ev));

  await api.onQueueUpdated((groupsNext) => {
    const unchanged = sameQueueStructure(state.groups, groupsNext);
    state.groups = groupsNext;
    if (unchanged) {
      if (state.tab === "queue") {
        for (const g of state.groups) {
          for (const it of g.items) {
            patchCardElement(g, it);
          }
        }
      }
    } else {
      render();
    }
  });

  await api.onCloseBlocked((activeCount) => {
    openCloseConfirmDialog(activeCount);
  });

  await api.onMenuAddFiles(async () => {
    const paths = await api.pickFiles(true);
    await handleAddPaths(paths);
  });

  await api.onMenuClearFinished(async () => {
    state.groups = await api.clearFinished();
    render();
  });

  await api.onNativeDrop(
    () => document.getElementById("drop-overlay")?.classList.add("visible"),
    () => document.getElementById("drop-overlay")?.classList.remove("visible"),
    (paths) => handleAddPaths(paths)
  );

  // macOS keyboard shortcuts (⌘↩ & ⌘S convert, ⌘O add files, ⌘K clear finished)
  window.addEventListener("keydown", async (e) => {
    if (!e.metaKey) return;
    const key = e.key.toLowerCase();
    if (key === "enter" || key === "s") {
      e.preventDefault();
      await api.startQueue();
      showToast(t().toastQueueStarted);
    } else if (key === "k") {
      e.preventDefault();
      state.groups = await api.clearFinished();
      render();
    } else if (key === "o") {
      e.preventDefault();
      const paths = await api.pickFiles(true);
      await handleAddPaths(paths);
    }
  });
}

bootstrap().catch((err) => {
  const app = document.getElementById("app");
  if (app) app.innerHTML = `<pre style="padding:20px;color:#ef4444;">Startup error: ${String(err)}</pre>`;
});
