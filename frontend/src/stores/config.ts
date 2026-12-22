import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { apiClient } from "@/api/client";
import type { AppConfig, AppUpdateInfo, ComponentProgressPayload, EncoderInfo } from "@/types";

export const useConfigStore = defineStore("config", () => {
  const config = ref<AppConfig>({
    ffmpeg_dir: "ffmpeg",
    ytdlp_path: "yt-dlp",
    deno_path: "deno",
    output_dir: "downloads",
    cookie_file: "",
    cookie_source: "file",
    ytdlp_channel: "Stable",
  });

  const appVersion = ref("0.6.0");
  const cookieOk = ref(false);
  const encoders = ref<EncoderInfo[]>([
    { value: "libx264", label: "H.264 (CPU x264)", backend: "cpu", hardware: false },
    { value: "libx265", label: "H.265 / HEVC (CPU x265)", backend: "cpu", hardware: false },
  ]);
  const toolStatuses = ref({
    ytdlp: { ok: false, version: "", path: "", checking: false, downloading: false },
    deno: { ok: false, version: "", path: "", checking: false, downloading: false },
    ffmpeg: { ok: false, version: "", path: "", checking: false, downloading: false },
  });

  const isDownloadingAll = ref(false);
  const downloadProgress = ref<Record<string, { percent: number; message: string }>>({});
  const hasMissingRequiredTools = computed(() => {
    return (
      !toolStatuses.value.ytdlp.ok || !toolStatuses.value.ffmpeg.ok || !toolStatuses.value.deno.ok
    );
  });

  const handleComponentProgress = (data: ComponentProgressPayload) => {
    downloadProgress.value[data.component] = {
      percent: data.percent,
      message: data.message,
    };

    if (isDownloadingAll.value) {
      let overall = 0;
      if (data.component === "ytdlp") {
        overall = Math.round(data.percent * 0.25);
      } else if (data.component === "deno") {
        overall = 25 + Math.round(data.percent * 0.3);
      } else if (data.component === "ffmpeg") {
        overall = 55 + Math.round(data.percent * 0.45);
      } else if (data.component === "all") {
        overall = data.percent;
      }
      downloadProgress.value.all = {
        percent: Math.min(overall, 100),
        message: data.message,
      };
    }
  };

  const appUpdateInfo = ref<AppUpdateInfo | null>(null);

  const checkAppUpdate = async () => {
    try {
      const res = await apiClient.checkAppUpdate();
      if (res?.ok) {
        appUpdateInfo.value = res;
      }
      return res;
    } catch (e) {
      console.error("checkAppUpdate error:", e);
      return null;
    }
  };

  const fetchEncoders = async () => {
    try {
      const res = await apiClient.detectEncoders();
      if (res?.encoders?.length) {
        encoders.value = res.encoders;
      }
    } catch (e) {
      console.error("fetchEncoders error:", e);
    }
  };

  const fetchConfig = async () => {
    try {
      const res = await apiClient.getConfig();
      if (res) {
        if (res.app_version) appVersion.value = res.app_version;
        config.value = {
          ffmpeg_dir: res.ffmpeg_dir || "ffmpeg",
          ytdlp_path: res.ytdlp_path || "yt-dlp",
          deno_path: res.deno_path || "deno",
          output_dir: res.output_dir || "downloads",
          cookie_file: res.cookie_file || "",
          cookie_source: res.cookie_source || "file",
          ytdlp_channel: res.ytdlp_channel || "Stable",
        };

        if (res.tools) {
          if (res.tools.ffmpeg) {
            toolStatuses.value.ffmpeg.ok = !!res.tools.ffmpeg.ok;
            toolStatuses.value.ffmpeg.version = res.tools.ffmpeg.version || "";
            toolStatuses.value.ffmpeg.path = res.tools.ffmpeg.path || "";
          }
          if (res.tools.ytdlp) {
            toolStatuses.value.ytdlp.ok = !!res.tools.ytdlp.ok;
            toolStatuses.value.ytdlp.version = res.tools.ytdlp.version || "";
            toolStatuses.value.ytdlp.path = res.tools.ytdlp.path || "";
          }
          if (res.tools.deno) {
            toolStatuses.value.deno.ok = !!res.tools.deno.ok;
            toolStatuses.value.deno.version = res.tools.deno.version || "";
            toolStatuses.value.deno.path = res.tools.deno.path || "";
          }
          if (res.tools.cookie) {
            cookieOk.value = !!res.tools.cookie.ok;
          }
        }
      }
    } catch (e) {
      console.error("fetchConfig error:", e);
    }
    if (toolStatuses.value.ffmpeg.ok) {
      await fetchEncoders();
    }
  };

  const saveConfig = async (partial?: Partial<AppConfig>) => {
    if (partial) {
      config.value = { ...config.value, ...partial };
    }
    const res = await apiClient.saveConfig(config.value);
    await fetchConfig();
    return res;
  };

  const checkComponent = async (name: "ytdlp" | "deno" | "ffmpeg") => {
    toolStatuses.value[name].checking = true;
    try {
      if (name === "ytdlp") {
        return await apiClient.updateYtdlp();
      } else if (name === "deno") {
        return await apiClient.checkDenoUpdate();
      }
      return await apiClient.checkFfmpegUpdate();
    } catch (e: unknown) {
      return { ok: false, msg: String(e) };
    } finally {
      toolStatuses.value[name].checking = false;
    }
  };

  const downloadComponent = async (name: "ytdlp" | "deno" | "ffmpeg" | "all") => {
    if (name === "all") {
      isDownloadingAll.value = true;
      downloadProgress.value.all = { percent: 1, message: "Подготовка к загрузке..." };
      toolStatuses.value.ytdlp.downloading = true;
      toolStatuses.value.deno.downloading = true;
      toolStatuses.value.ffmpeg.downloading = true;
    } else {
      toolStatuses.value[name].downloading = true;
      downloadProgress.value[name] = { percent: 1, message: "Подключение..." };
    }

    try {
      const res = await apiClient.downloadTool(name);
      await fetchConfig();
      return res;
    } catch (e: unknown) {
      return { ok: false, msg: String(e) };
    } finally {
      if (name === "all") {
        isDownloadingAll.value = false;
        toolStatuses.value.ytdlp.downloading = false;
        toolStatuses.value.deno.downloading = false;
        toolStatuses.value.ffmpeg.downloading = false;
      } else {
        toolStatuses.value[name].downloading = false;
      }
    }
  };

  const checkAllComponents = async () => {
    await fetchConfig();
  };

  return {
    config,
    appVersion,
    cookieOk,
    encoders,
    toolStatuses,
    appUpdateInfo,
    fetchConfig,
    fetchEncoders,
    saveConfig,
    checkComponent,
    checkAllComponents,
    checkAppUpdate,
    downloadComponent,
    handleComponentProgress,
    isDownloadingAll,
    downloadProgress,
    hasMissingRequiredTools,
  };
});
