import type {
  AppConfig,
  AppUpdateInfo,
  BackendConfigResponse,
  MediaStreamTechSpecs,
  OperationResult,
  YtVideoMetadata,
} from "@/types";

interface ClipForgeNativeApi {
  get_config: () => Promise<BackendConfigResponse>;
  save_config: (cfg: Partial<AppConfig>) => Promise<BackendConfigResponse>;
  select_files: () => Promise<string[]>;
  select_watermark_file: () => Promise<string | null>;
  select_audio_file: () => Promise<string | null>;
  select_cookies_file: () => Promise<string | null>;
  select_folder: () => Promise<string | null>;
  get_media_info: (path: string) => Promise<MediaStreamTechSpecs>;
  preview_file: (path: string) => Promise<OperationResult>;
  open_in_explorer: (path: string) => Promise<OperationResult>;
  delete_file: (path: string) => Promise<OperationResult>;
  start_operation: (
    op: string,
    file: string,
    params: Record<string, unknown>,
  ) => Promise<OperationResult>;
  start_batch: (
    op: string,
    files: string[],
    params: Record<string, unknown>,
  ) => Promise<OperationResult>;
  start_download: (params: Record<string, unknown>) => Promise<OperationResult>;
  analyze_url: (params: Record<string, unknown>) => Promise<YtVideoMetadata>;
  update_ytdlp: () => Promise<OperationResult>;
  check_deno_update: () => Promise<OperationResult>;
  check_ffmpeg_update: () => Promise<OperationResult>;
  download_tool: (name: string) => Promise<OperationResult>;
  check_app_update: () => Promise<AppUpdateInfo>;
  install_app_update: (downloadUrl: string, sha256?: string) => Promise<OperationResult>;
  cancel: () => Promise<OperationResult>;
}

declare global {
  interface Window {
    __clipforge?: {
      api: ClipForgeNativeApi;
    };
  }
}

class ApiClient {
  private get rawApi(): ClipForgeNativeApi | null {
    if (typeof window !== "undefined" && window.__clipforge?.api) {
      return window.__clipforge.api;
    }
    return null;
  }

  async getConfig(): Promise<BackendConfigResponse> {
    if (!this.rawApi) {
      return {
        ffmpeg_dir: "ffmpeg",
        ytdlp_path: "yt-dlp",
        deno_path: "deno",
        output_dir: "downloads",
        cookie_file: "",
        cookie_source: "file",
        ytdlp_channel: "Stable",
      };
    }
    return this.rawApi.get_config();
  }

  async saveConfig(cfg: Partial<AppConfig>): Promise<BackendConfigResponse> {
    if (!this.rawApi) return {};
    return this.rawApi.save_config(cfg);
  }

  async selectFiles(): Promise<string[]> {
    if (!this.rawApi) return [];
    return this.rawApi.select_files();
  }

  async selectWatermarkFile(): Promise<string | null> {
    if (!this.rawApi) return null;
    return this.rawApi.select_watermark_file();
  }

  async selectAudioFile(): Promise<string | null> {
    if (!this.rawApi) return null;
    return this.rawApi.select_audio_file();
  }

  async selectCookiesFile(): Promise<string | null> {
    if (!this.rawApi) return null;
    return this.rawApi.select_cookies_file();
  }

  async selectFolder(): Promise<string | null> {
    if (!this.rawApi) return null;
    return this.rawApi.select_folder();
  }

  async getMediaInfo(filePath: string): Promise<MediaStreamTechSpecs> {
    if (!this.rawApi) return {};
    return this.rawApi.get_media_info(filePath);
  }

  async previewFile(path: string): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false };
    return this.rawApi.preview_file(path);
  }

  async openInExplorer(path: string): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false };
    return this.rawApi.open_in_explorer(path);
  }

  async deleteFile(path: string): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false };
    return this.rawApi.delete_file(path);
  }

  async startOperation(
    op: string,
    file: string,
    params: Record<string, unknown>,
  ): Promise<OperationResult> {
    if (!this.rawApi) return { error: "Native API unavailable" };
    return this.rawApi.start_operation(op, file, params);
  }

  async startBatch(
    op: string,
    files: string[],
    params: Record<string, unknown>,
  ): Promise<OperationResult> {
    if (!this.rawApi) return { error: "Native API unavailable" };
    return this.rawApi.start_batch(op, files, params);
  }

  async startDownload(params: Record<string, unknown>): Promise<OperationResult> {
    if (!this.rawApi) return { error: "Native API unavailable" };
    return this.rawApi.start_download(params);
  }

  async analyzeUrl(
    urlOrParams: string | Record<string, unknown>,
    cookie_source = "file",
    cookie_file = "",
  ): Promise<YtVideoMetadata> {
    const params =
      typeof urlOrParams === "string"
        ? { url: urlOrParams, cookie_source, cookie_file }
        : urlOrParams;
    if (!this.rawApi) return { ok: false, title: "", error: "Native API unavailable" };
    return this.rawApi.analyze_url(params);
  }

  async updateYtdlp(): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.update_ytdlp();
  }

  async checkDenoUpdate(): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.check_deno_update();
  }

  async checkFfmpegUpdate(): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.check_ffmpeg_update();
  }

  async downloadTool(name: string): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.download_tool(name);
  }

  async checkAppUpdate(): Promise<AppUpdateInfo> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.check_app_update();
  }

  async installAppUpdate(downloadUrl: string, sha256?: string): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false, msg: "Native API unavailable" };
    return this.rawApi.install_app_update(downloadUrl, sha256);
  }

  async cancel(): Promise<OperationResult> {
    if (!this.rawApi) return { ok: false };
    return this.rawApi.cancel();
  }
}

export const apiClient = new ApiClient();
