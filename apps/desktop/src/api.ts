import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AppSettings,
  ConversionGroup,
  GroupOptions,
  HistoryRecord,
  ItemOverrides,
  MediaInfo,
  MediaMetadata,
  MetadataUpdate,
  MultiPresetResult,
  Preset,
  ProgressEvent,
  QualityTier,
  QueueItem,
  SystemInfo,
} from "./types";

export const api = {
  getSystemInfo: () => invoke<SystemInfo>("get_system_info"),
  setMaxConcurrency: (value: number) => invoke<number>("set_max_concurrency", { value }),
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("save_settings", { settings }),

  listPresets: () => invoke<Preset[]>("list_presets"),
  upsertCustomPreset: (preset: Preset) => invoke<Preset[]>("upsert_custom_preset", { preset }),
  deleteCustomPreset: (id: string) => invoke<Preset[]>("delete_custom_preset", { id }),

  listGroups: () => invoke<ConversionGroup[]>("list_groups"),
  addFiles: (paths: string[], targetGroupId?: string, createNewGroup?: boolean) =>
    invoke<ConversionGroup[]>("add_files", {
      paths,
      targetGroupId: targetGroupId ?? null,
      createNewGroup: createNewGroup ?? false,
    }),
  updateGroup: (
    groupId: string,
    patch: { name?: string; presetId?: string; options?: GroupOptions }
  ) =>
    invoke<ConversionGroup>("update_group", {
      groupId,
      name: patch.name ?? null,
      presetId: patch.presetId ?? null,
      options: patch.options ?? null,
    }),
  updateItemOverrides: (groupId: string, itemId: string, overrides: ItemOverrides) =>
    invoke<QueueItem>("update_item_overrides", { groupId, itemId, overrides }),
  removeItem: (groupId: string, itemId: string) =>
    invoke<ConversionGroup[]>("remove_item", { groupId, itemId }),
  removeGroup: (groupId: string) => invoke<ConversionGroup[]>("remove_group", { groupId }),
  clearFinished: () => invoke<ConversionGroup[]>("clear_finished"),

  startQueue: (groupId?: string) => invoke<void>("start_queue", { groupId: groupId ?? null }),
  reconvertItem: (groupId: string, itemId: string) =>
    invoke<ConversionGroup[]>("reconvert_item", { groupId, itemId }),
  reconvertGroup: (groupId: string) => invoke<ConversionGroup[]>("reconvert_group", { groupId }),
  cancelItem: (itemId: string) => invoke<boolean>("cancel_item", { itemId }),
  cancelAll: () => invoke<void>("cancel_all"),
  hasActiveJobs: () => invoke<boolean>("has_active_jobs"),
  cancelAndClose: () => invoke<void>("cancel_and_close"),

  listHistory: (limit = 100) => invoke<HistoryRecord[]>("list_history", { limit }),
  clearHistory: () => invoke<void>("clear_history"),
  probeSingleFile: (path: string) => invoke<MediaInfo>("probe_single_file", { path }),
  revealInFinder: (path: string) => invoke<void>("reveal_in_finder", { path }),

  // Media utility tools
  mp4Faststart: (input: string) => invoke<string>("tool_mp4_faststart", { input }),
  audioImageToVideo: (imagePath: string, audioPath: string, quality?: QualityTier) =>
    invoke<string>("tool_audio_image_to_video", {
      imagePath,
      audioPath,
      quality: quality ?? "medium",
    }),
  videoToImages: (input: string, fps: number, format: string) =>
    invoke<string[]>("tool_video_to_images", { input, fps, format }),
  exportTrack: (input: string, streamIndex: number, streamType: string, codec: string) =>
    invoke<string>("tool_export_track", { input, streamIndex, streamType, codec }),
  multiPreset: (input: string, presetIds: string[], quality?: QualityTier) =>
    invoke<MultiPresetResult[]>("tool_multi_preset", {
      input,
      presetIds,
      quality: quality ?? "medium",
    }),
  readMetadata: (path: string) => invoke<MediaMetadata>("tool_read_metadata", { path }),
  writeMetadata: (path: string, update: MetadataUpdate, inPlace = false) =>
    invoke<MediaMetadata>("tool_write_metadata", { path, update, inPlace }),

  // Native dialogs
  pickFiles: async (multiple = true, filters?: { name: string; extensions: string[] }[]) => {
    const res = await open({ multiple, directory: false, filters });
    if (!res) return [];
    return Array.isArray(res) ? res : [res];
  },
  pickDirectory: async () => {
    const res = await open({ multiple: false, directory: true });
    return typeof res === "string" ? res : null;
  },

  // Events
  onProgress: (cb: (ev: ProgressEvent) => void): Promise<UnlistenFn> =>
    listen<ProgressEvent>("conversion-progress", (e) => cb(e.payload)),
  onQueueUpdated: (cb: (groups: ConversionGroup[]) => void): Promise<UnlistenFn> =>
    listen<ConversionGroup[]>("queue-updated", (e) => cb(e.payload)),
  onCloseBlocked: (cb: (activeCount: number) => void): Promise<UnlistenFn> =>
    listen<number>("close-blocked-converting", (e) => cb(e.payload)),
  onMenuAddFiles: (cb: () => void): Promise<UnlistenFn> =>
    listen<void>("menu-add-files", () => cb()),
  onMenuClearFinished: (cb: () => void): Promise<UnlistenFn> =>
    listen<void>("menu-clear-finished", () => cb()),
  onNativeDrop: (
    onEnter: () => void,
    onLeave: () => void,
    onDrop: (paths: string[]) => void
  ): Promise<UnlistenFn> =>
    getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === "enter" || event.payload.type === "over") {
        onEnter();
      } else if (event.payload.type === "leave") {
        onLeave();
      } else if (event.payload.type === "drop") {
        onLeave();
        if (event.payload.paths.length > 0) {
          onDrop(event.payload.paths);
        }
      }
    }),
};
