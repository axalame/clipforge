import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it } from "vitest";
import { useConfigStore } from "@/stores/config";
import { useQueueStore } from "@/stores/queue";
import { useTaskStore } from "@/stores/task";

describe("Pinia stores", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    localStorage.clear();
  });

  it("taskStore recovers items stuck in downloading on load", () => {
    localStorage.setItem(
      "yt_download_history",
      JSON.stringify([
        {
          id: "stuck-1",
          url: "https://youtube.com/watch?v=1",
          title: "Interrupted",
          status: "downloading",
          progress: 42,
          speed: "2 MB/s",
          eta: "00:10",
        },
        {
          id: "done-1",
          url: "https://youtube.com/watch?v=2",
          title: "Completed",
          status: "completed",
          progress: 100,
        },
      ]),
    );

    const taskStore = useTaskStore();
    expect(taskStore.downloadHistory).toHaveLength(2);
    expect(taskStore.downloadHistory[0].status).toBe("cancelled");
    expect(taskStore.downloadHistory[0].speed).toBe("");
    expect(taskStore.downloadHistory[1].status).toBe("completed");
  });

  it("taskStore adds and clears download history", () => {
    const taskStore = useTaskStore();
    taskStore.addHistoryItem({
      id: "h1",
      url: "https://example.com/v",
      title: "Sample",
      status: "completed",
      progress: 100,
    });
    expect(taskStore.downloadHistory).toHaveLength(1);
    taskStore.clearHistory();
    expect(taskStore.downloadHistory).toHaveLength(0);
  });

  it("queueStore adds, selects, removes, and clears files", async () => {
    const queueStore = useQueueStore();
    await queueStore.addFiles(["C:\\videos\\one.mp4", "C:\\videos\\two.mp4"]);
    expect(queueStore.fileQueue).toHaveLength(2);
    expect(queueStore.activeFileName).toBe("one.mp4");
    expect(queueStore.activeVideoSrc).toContain(encodeURIComponent("C:\\videos\\one.mp4"));

    // Duplicate path should not be added twice
    await queueStore.addFiles(["C:\\videos\\one.mp4"]);
    expect(queueStore.fileQueue).toHaveLength(2);

    queueStore.removeFile("C:\\videos\\one.mp4");
    expect(queueStore.fileQueue).toHaveLength(1);
    expect(queueStore.activeFileName).toBe("two.mp4");

    queueStore.clearQueue();
    expect(queueStore.fileQueue).toHaveLength(0);
    expect(queueStore.activeFile).toBeNull();
  });

  it("configStore tracks missing required tools and overall download progress", () => {
    const configStore = useConfigStore();
    expect(configStore.hasMissingRequiredTools).toBe(true);

    configStore.toolStatuses.ytdlp.ok = true;
    configStore.toolStatuses.deno.ok = true;
    configStore.toolStatuses.ffmpeg.ok = true;
    expect(configStore.hasMissingRequiredTools).toBe(false);

    configStore.isDownloadingAll = true;
    configStore.handleComponentProgress({ component: "ytdlp", message: "dl", percent: 100 });
    expect(configStore.downloadProgress.all.percent).toBe(25);
    configStore.handleComponentProgress({ component: "deno", message: "dl", percent: 100 });
    expect(configStore.downloadProgress.all.percent).toBe(55);
    configStore.handleComponentProgress({ component: "ffmpeg", message: "dl", percent: 100 });
    expect(configStore.downloadProgress.all.percent).toBe(100);
  });
});
