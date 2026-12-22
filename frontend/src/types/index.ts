export type StudioNav =
  | "download"
  | "trim"
  | "geometry"
  | "effects"
  | "audio"
  | "export"
  | "pipeline"
  | "media"
  | "settings";

export type ThemeMode = "system" | "dark" | "light";

export interface VideoStreamInfo {
  codec: string;
  codec_long: string;
  width: number;
  height: number;
  resolution: string;
  fps: number;
  aspect_ratio: string;
  pix_fmt: string;
}

export interface AudioStreamInfo {
  codec: string;
  codec_long: string;
  sample_rate: number;
  channels: number;
  bitrate_kbps: number;
}

export interface MediaTags {
  title: string;
  artist: string;
  comment: string;
  date: string;
}

/** Matches the JSON returned by Rust `media_info::get_media_info`. */
export interface MediaStreamTechSpecs {
  ok?: boolean;
  error?: string;
  filename?: string;
  path?: string;
  size_bytes?: number;
  size_mb?: number;
  duration?: number;
  duration_str?: string;
  bitrate_kbps?: number;
  format_name?: string;
  video?: VideoStreamInfo | null;
  audio?: AudioStreamInfo | null;
  tags?: MediaTags;
}

export interface QueueFileItem {
  id: string;
  path: string;
  name: string;
  size_mb?: number;
  duration?: number;
  status?: "ready" | "processing" | "done" | "error";
  progress?: number;
  error?: string;
}

export interface YtVideoFormat {
  format_id: string;
  height?: number;
  resolution?: string;
  ext?: string;
  fps?: number;
  codec?: string;
  abr?: number;
  size_mb?: number;
  label?: string;
}

export interface YtVideoMetadata {
  ok: boolean;
  title: string;
  thumbnail?: string;
  duration?: string;
  duration_sec?: number;
  resolution?: string;
  uploader?: string;
  view_count?: number;
  video_formats?: YtVideoFormat[];
  audio_formats?: YtVideoFormat[];
  error?: string;
}

export interface DownloadHistoryItem {
  id: string;
  url: string;
  title: string;
  thumbnail?: string;
  format?: string;
  size?: string;
  duration?: string | number;
  resolution?: string;
  container?: string;
  date?: string;
  outputPath?: string;
  status: "downloading" | "completed" | "cancelled" | "failed";
  progress: number;
  speed?: string;
  eta?: string;
  error?: string;
  timestamp?: number;
}

export interface ToolStatusEntry {
  ok: boolean;
  version?: string;
  path?: string;
  channel?: string;
  msg?: string;
}

export interface BackendToolsStatus {
  ytdlp?: ToolStatusEntry;
  deno?: ToolStatusEntry;
  ffmpeg?: ToolStatusEntry;
  ffprobe?: ToolStatusEntry;
  cookie?: { ok: boolean; path: string };
  output_dir?: { ok: boolean; path: string };
}

/** Backend response payload from Rust `get_config` / `save_config`. */
export interface BackendConfigResponse {
  app_version?: string;
  ffmpeg_dir?: string;
  ytdlp_path?: string;
  deno_path?: string;
  ytdlp_channel?: string;
  cookie_source?: string;
  cookie_file?: string;
  output_dir?: string;
  tools?: BackendToolsStatus;
  media_server_url?: string;
}

export interface AppConfig {
  ffmpeg_dir: string;
  ytdlp_path: string;
  deno_path: string;
  output_dir: string;
  cookie_file: string;
  cookie_source: string;
  ytdlp_channel: string;
}

export interface AppUpdateInfo {
  ok?: boolean;
  has_update?: boolean;
  current_version?: string;
  latest_version?: string;
  download_url?: string;
  sha256?: string;
  release_name?: string;
  release_notes?: string;
  size?: number;
  msg?: string;
}

export interface ComponentProgressPayload {
  component: string;
  message: string;
  percent: number;
}

export interface TaskProgressPayload {
  percent: number;
  speed?: string;
  eta?: string;
  size?: string;
  total_size?: string;
  time?: string;
  fps?: number;
  frame?: number;
}

export interface TaskStartedPayload {
  operation?: string;
  platform?: string;
  cmd?: string;
}

export interface TaskCompletePayload {
  output?: string;
  message?: string;
}

export interface TaskErrorPayload {
  error: string;
}

export interface BatchFileStartPayload {
  index: number;
  total: number;
  name: string;
}

export interface BatchCompletePayload {
  processed: number;
  total: number;
}

export interface OperationResult {
  ok?: boolean;
  status?: string;
  output?: string;
  msg?: string;
  error?: string;
  has_update?: boolean;
  is_latest?: boolean;
  updated?: boolean;
  two_pass?: boolean;
  remote_version?: string;
  local_version?: string;
  version?: string;
  path?: string;
}

export interface EncoderInfo {
  value: string;
  label: string;
  backend: "cpu" | "nvenc" | "qsv" | "amf";
  hardware: boolean;
}

export interface DetectEncodersResponse {
  ok: boolean;
  encoders: EncoderInfo[];
}

export interface CropDetectResponse {
  ok: boolean;
  width?: number;
  height?: number;
  x?: number;
  y?: number;
  error?: string;
}
