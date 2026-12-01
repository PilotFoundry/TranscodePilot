export type MediaKind = "video" | "audio" | "image" | "pdf" | "unknown";
export type QualityTier = "low" | "medium" | "high" | "ultra" | "custom" | "copy";
export type PresetKind =
  | "video"
  | "animation"
  | "audio"
  | "image"
  | "pdf_from_images"
  | "pdf_merge"
  | "pdf_to_images"
  | "custom_ffmpeg";
export type Rotate = "none" | "cw90" | "cw180" | "ccw90";
export type Flip = "none" | "horizontal" | "vertical";
export type SubtitleMode = "auto_soft" | "burn_in" | "disable";
export type JobStatus = "pending" | "running" | "completed" | "failed" | "cancelled";

export interface HwCapabilities {
  ffmpeg_version: string;
  rsvg_version: string | null;
  h264_videotoolbox: boolean;
  hevc_videotoolbox: boolean;
  prores_videotoolbox: boolean;
  aac_audiotoolbox: boolean;
  libwebp_anim: boolean;
  libsvtav1: boolean;
  libx264: boolean;
  libx265: boolean;
  libvpx_vp9: boolean;
  libopus: boolean;
  libmp3lame: boolean;
}

export interface ToolPaths {
  ffmpeg: string;
  ffprobe: string;
  rsvg_convert: string | null;
  sips: string | null;
  pdftoppm: string | null;
}

export interface SystemInfo {
  tools: ToolPaths | null;
  capabilities: HwCapabilities;
  max_concurrency: number;
  startup_error: string | null;
}

export interface AppSettings {
  max_concurrency: number;
  default_output_dir: string | null;
  ffmpeg_path: string | null;
  ffprobe_path: string | null;
  rsvg_convert_path: string | null;
}

export interface TrackInfo {
  index: number;
  stream_type: string;
  codec: string;
  language: string | null;
  title: string | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  pix_fmt: string | null;
  sample_rate: number | null;
  channels: number | null;
  bitrate_bps: number | null;
  is_bitmap_subtitle: boolean;
}

export interface ExternalSubtitle {
  path: string;
  language: string | null;
}

export interface MediaInfo {
  path: string;
  file_name: string;
  size_bytes: number;
  kind: MediaKind;
  format_name: string | null;
  duration_secs: number | null;
  bitrate_bps: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  page_count: number | null;
  video_tracks: TrackInfo[];
  audio_tracks: TrackInfo[];
  subtitle_tracks: TrackInfo[];
  external_subtitles: ExternalSubtitle[];
}

export interface CustomQuality {
  video_bitrate_kbps: number | null;
  video_max_bitrate_kbps: number | null;
  crf: number | null;
  cq: number | null;
  fps: number | null;
  audio_bitrate_kbps: number | null;
  audio_sample_rate: number | null;
  audio_channels: number | null;
}

export interface Preset {
  id: string;
  name: string;
  description: string;
  kind: PresetKind;
  extension: string;
  container: string;
  video_codec: string | null;
  video_tag: string | null;
  audio_codec: string | null;
  faststart: boolean;
  default_quality: QualityTier;
  custom_quality: CustomQuality | null;
  custom_args: string[];
  builtin: boolean;
  enabled: boolean;
  compatible_inputs: MediaKind[];
}

export interface CropRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface TrimRange {
  start_secs: number;
  end_secs: number | null;
}

export interface SubtitleConfig {
  mode: SubtitleMode;
  track_index: number | null;
  external_path: string | null;
  language: string | null;
}

export type OutputDestination =
  | { type: "same_as_source" }
  | { type: "directory"; path: string };

export interface GroupOptions {
  quality: QualityTier;
  custom_quality: CustomQuality | null;
  max_width: number | null;
  max_height: number | null;
  rotate: Rotate;
  flip: Flip;
  volume_db: number;
  stitch: boolean;
  target_size_mb: number | null;
  prefer_hw_accel: boolean;
  destination: OutputDestination;
  overwrite: boolean;
  delete_source_after: boolean;
  pdf_dpi: number;
  svg_scale: number;
  white_background: boolean;
}

export interface ItemOverrides {
  crop: CropRect | null;
  trim: TrimRange | null;
  subtitles: SubtitleConfig;
  audio_track: number | null;
}

export interface QueueItem {
  id: string;
  media: MediaInfo;
  overrides: ItemOverrides;
  status: JobStatus;
  progress: number;
  speed: string | null;
  eta_secs: number | null;
  output_paths: string[];
  used_hw_accel: boolean;
  error: string | null;
}

export interface ConversionGroup {
  id: string;
  name: string;
  kind: MediaKind;
  preset_id: string;
  options: GroupOptions;
  items: QueueItem[];
}

export interface ProgressEvent {
  group_id: string;
  item_id: string;
  status: JobStatus;
  percent: number;
  speed: string | null;
  eta_secs: number | null;
  output_paths: string[];
  used_hw_accel: boolean;
  message: string | null;
}

export interface HistoryRecord {
  id: string;
  timestamp: string;
  inputs: string[];
  outputs: string[];
  preset_id: string;
  used_hw_accel: boolean;
  success: boolean;
  error: string | null;
  outputs_exist?: boolean;
}

export interface MediaMetadata {
  path: string;
  title: string | null;
  artist: string | null;
  album: string | null;
  year: number | null;
  genre: string | null;
  track: number | null;
  comment: string | null;
  duration_secs: number | null;
  bitrate_kbps: number | null;
  sample_rate: number | null;
  backend: string;
}

export interface MetadataUpdate {
  title: string | null;
  artist: string | null;
  album: string | null;
  year: number | null;
  genre: string | null;
  track: number | null;
  comment: string | null;
}

export interface MultiPresetResult {
  preset_id: string;
  output_path: string | null;
  success: boolean;
  error: string | null;
}
