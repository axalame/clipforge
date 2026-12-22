import { defineStore } from "pinia";
import { ref } from "vue";
import { i18n } from "@/locales";
import { useConfigStore } from "@/stores/config";
import { useQueueStore } from "@/stores/queue";
import type {
  BatchCompletePayload,
  BatchFileStartPayload,
  ComponentProgressPayload,
  DownloadHistoryItem,
  TaskCompletePayload,
  TaskErrorPayload,
  TaskProgressPayload,
  TaskStartedPayload,
} from "@/types";
import { showAppNotification } from "@/utils/notification";

interface BackendWindowCallbacks {
  onTaskStarted?: (d: TaskStartedPayload) => void;
  onTaskProgress?: (p: TaskProgressPayload) => void;
  onTaskLog?: (line: string | { text?: string }) => void;
  onTaskComplete?: (d: TaskCompletePayload) => void;
  onTaskCancelled?: () => void;
  onTaskError?: (d: TaskErrorPayload) => void;
  onBatchFileStart?: (d: BatchFileStartPayload) => void;
  onBatchComplete?: (d: BatchCompletePayload) => void;
  onComponentProgress?: (data: ComponentProgressPayload) => void;
  onDragState?: (active: boolean) => void;
  onFilesDropped?: (paths: string[]) => void;
}

export const useTaskStore = defineStore("task", () => {
  const isRunning = ref<boolean>(false);
  const progressPercent = ref<number>(0);
  const statusText = ref<string>("");
  const currentOperation = ref<string>("");
  const currentPlatform = ref<string>("");
  const metricsText = ref<string>("");
  const latestOutput = ref<string>("");
  const terminalLogs = ref<string>("");
  const isDraggingOver = ref<boolean>(false);

  // Load download history and recover items left stuck in "downloading" after an abrupt exit
  const loadHistory = (): DownloadHistoryItem[] => {
    try {
      const raw = localStorage.getItem("yt_download_history");
      if (!raw) return [];
      const parsed = JSON.parse(raw) as DownloadHistoryItem[];
      if (!Array.isArray(parsed)) return [];
      let changed = false;
      const sanitized = parsed.map((item) => {
        if (item.status === "downloading") {
          changed = true;
          return { ...item, status: "cancelled" as const, speed: "", eta: "" };
        }
        return item;
      });
      if (changed) {
        localStorage.setItem("yt_download_history", JSON.stringify(sanitized.slice(0, 100)));
      }
      return sanitized;
    } catch {
      return [];
    }
  };

  const downloadHistory = ref<DownloadHistoryItem[]>(loadHistory());

  const saveHistory = () => {
    try {
      localStorage.setItem(
        "yt_download_history",
        JSON.stringify(downloadHistory.value.slice(0, 100)),
      );
    } catch {}
  };

  const addHistoryItem = (item: DownloadHistoryItem) => {
    downloadHistory.value.unshift(item);
    saveHistory();
  };

  const clearHistory = () => {
    downloadHistory.value = [];
    saveHistory();
  };

  const t = (key: string, params?: Record<string, string | number>) =>
    (i18n.global as unknown as { t: (k: string, p?: Record<string, string | number>) => string }).t(
      key,
      params,
    );

  // Register all global backend event callbacks in one place
  const initBackendEvents = () => {
    if (typeof window === "undefined") return;
    const win = window as unknown as BackendWindowCallbacks;
    const configStore = useConfigStore();

    win.onComponentProgress = (data: ComponentProgressPayload) => {
      configStore.handleComponentProgress(data);
    };

    const queueStore = useQueueStore();
    win.onDragState = (active: boolean) => {
      isDraggingOver.value = active;
    };
    win.onFilesDropped = (paths: string[]) => {
      isDraggingOver.value = false;
      const media = paths.filter((p) =>
        /\.(mp4|mkv|webm|mov|avi|flv|wmv|ts|m4v|mp3|wav|ogg|m4a|flac|aac|opus)$/i.test(p),
      );
      if (media.length > 0) {
        queueStore.addFiles(media);
        showAppNotification(
          "info",
          t("dnd_added_title") || "Файлы добавлены",
          `${media.length} ${t("dnd_added_suffix") || "файл(ов) добавлено в очередь"}`,
        );
      }
    };

    win.onTaskStarted = (d: TaskStartedPayload) => {
      isRunning.value = true;
      progressPercent.value = 5;
      latestOutput.value = "";
      currentPlatform.value = d.platform || "";
      const opName = d.platform ? t("download_from", { platform: d.platform }) : d.operation || "";
      currentOperation.value = opName;
      statusText.value = `${t("status_running_prefix")}${opName}`;
      terminalLogs.value += `[START] ${d.cmd || ""}\n`;
    };

    win.onTaskProgress = (p: TaskProgressPayload) => {
      if (p.percent >= 0) {
        progressPercent.value = p.percent;
        if (currentOperation.value) {
          statusText.value = `${currentOperation.value}: ${p.percent}%`;
        } else {
          statusText.value = `${t("status_processing_prefix")}${p.percent}%`;
        }
      }
      const m: string[] = [];
      if (p.speed) m.push(`${t("status_speed_prefix")}${p.speed}`);
      if (p.eta) m.push(`ETA: ${p.eta}`);
      if (p.size || p.total_size) m.push(`${t("status_size_prefix")}${p.size || p.total_size}`);
      metricsText.value = m.join(" • ");

      const activeItem = downloadHistory.value.find((item) => item.status === "downloading");
      if (activeItem) {
        if (p.percent >= 0) activeItem.progress = p.percent;
        if (p.speed) activeItem.speed = p.speed;
        if (p.eta) activeItem.eta = p.eta;
      }
    };

    win.onTaskLog = (l: string | { text?: string }) => {
      const str = typeof l === "object" && l !== null && l.text ? l.text : String(l);
      let newLogs = `${terminalLogs.value}${str}\n`;
      if (newLogs.length > 250000) {
        newLogs = `... [output truncated] ...\n${newLogs.slice(-150000)}`;
      }
      terminalLogs.value = newLogs;
    };

    win.onTaskComplete = (d: TaskCompletePayload) => {
      isRunning.value = false;
      progressPercent.value = 100;
      currentOperation.value = "";
      currentPlatform.value = "";
      statusText.value = d.message || t("status_success_done");
      metricsText.value = "";
      if (d.output) latestOutput.value = d.output;

      const activeItem = downloadHistory.value.find((item) => item.status === "downloading");
      if (activeItem) {
        activeItem.status = "completed";
        activeItem.progress = 100;
        if (d.output) activeItem.outputPath = d.output;
        saveHistory();

        showAppNotification(
          "success",
          t("notify_download_success") || "Скачивание завершено",
          activeItem.title || t("notify_video_downloaded") || "Видео успешно сохранено",
        );
      } else {
        showAppNotification(
          "success",
          t("notify_video_ready") || "Видео готово",
          d.message || t("notify_processing_finished") || "Обработка успешно завершена",
        );
      }
    };

    win.onTaskCancelled = () => {
      isRunning.value = false;
      progressPercent.value = 0;
      currentOperation.value = "";
      currentPlatform.value = "";
      statusText.value = t("status_op_cancelled");
      terminalLogs.value += "\n[CANCELLED BY USER]\n";

      const activeItem = downloadHistory.value.find((item) => item.status === "downloading");
      if (activeItem) {
        activeItem.status = "cancelled";
        saveHistory();
      }

      showAppNotification(
        "warning",
        t("notify_cancelled") || "Операция отменена",
        t("notify_cancelled_desc") || "Процесс был остановлен пользователем",
      );
    };

    win.onTaskError = (d: TaskErrorPayload) => {
      isRunning.value = false;
      progressPercent.value = 0;
      currentOperation.value = "";
      currentPlatform.value = "";
      statusText.value = t("status_op_failed");
      terminalLogs.value += `\n[ERROR] ${d.error}\n`;

      const activeItem = downloadHistory.value.find((item) => item.status === "downloading");
      if (activeItem) {
        activeItem.status = "failed";
        activeItem.error = d.error || t("status_download_failed");
        saveHistory();
      }

      showAppNotification(
        "error",
        t("status_op_failed") || "Ошибка выполнения",
        d.error || t("status_download_failed") || "Произошла ошибка при выполнении",
      );
    };

    win.onBatchFileStart = (d: BatchFileStartPayload) => {
      statusText.value = `${t("status_batch_item")} (${d.index}/${d.total}): ${d.name}`;
      terminalLogs.value += `\n--- File ${d.index}/${d.total}: ${d.name} ---\n`;
    };

    win.onBatchComplete = (d: BatchCompletePayload) => {
      isRunning.value = false;
      progressPercent.value = 100;
      statusText.value = `${t("status_batch_done")} (${d.processed}/${d.total})`;
      terminalLogs.value += `\n[BATCH PROCESSING COMPLETE] Processed: ${d.processed}\n`;

      showAppNotification(
        "success",
        t("notify_batch_ready") || "Пакетная обработка завершена",
        t("notify_batch_finished") || "Все файлы успешно обработаны",
      );
    };
  };

  return {
    isRunning,
    progressPercent,
    statusText,
    currentOperation,
    currentPlatform,
    metricsText,
    latestOutput,
    terminalLogs,
    isDraggingOver,
    downloadHistory,
    addHistoryItem,
    clearHistory,
    saveHistory,
    initBackendEvents,
  };
});
