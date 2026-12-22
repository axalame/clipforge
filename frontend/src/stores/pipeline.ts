import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { apiClient } from "@/api/client";
import { useAppStore } from "@/stores/app";
import { useConfigStore } from "@/stores/config";
import { useQueueStore } from "@/stores/queue";
import type { StudioNav } from "@/types";

export type PipelineStepType =
  | "trim"
  | "multi_trim"
  | "reverse"
  | "change_speed"
  | "crop"
  | "resize"
  | "rotate"
  | "change_fps"
  | "smart_blur_9_16"
  | "add_watermark"
  | "add_text_overlay"
  | "add_timestamp"
  | "blur_video"
  | "overlay"
  | "normalize_audio"
  | "mute_video"
  | "replace_audio"
  | "apply_metadata"
  | "convert"
  | "compress";

export type PipelineStepSource = "auto" | "manual" | "preset";

export interface PipelineStep {
  id: string;
  type: PipelineStepType;
  enabled: boolean;
  source: PipelineStepSource;
  params: Record<string, unknown>;
}

export interface PipelinePresetDef {
  id: string;
  name: string;
  desc: string;
  builtin?: boolean;
  steps: Array<{
    type: PipelineStepType;
    enabled: boolean;
    params: Record<string, unknown>;
  }>;
}

export const STEP_ROUTE_MAP: Record<PipelineStepType, { nav: StudioNav; subtab: string }> = {
  trim: { nav: "trim", subtab: "trim" },
  multi_trim: { nav: "trim", subtab: "multi" },
  reverse: { nav: "trim", subtab: "reverse" },
  change_speed: { nav: "trim", subtab: "speed" },
  crop: { nav: "geometry", subtab: "crop" },
  resize: { nav: "geometry", subtab: "resize" },
  rotate: { nav: "geometry", subtab: "rotate" },
  change_fps: { nav: "geometry", subtab: "fps" },
  smart_blur_9_16: { nav: "geometry", subtab: "shorts" },
  add_watermark: { nav: "effects", subtab: "watermark" },
  add_text_overlay: { nav: "effects", subtab: "text" },
  add_timestamp: { nav: "effects", subtab: "timestamp" },
  blur_video: { nav: "effects", subtab: "blur" },
  overlay: { nav: "effects", subtab: "pip" },
  normalize_audio: { nav: "audio", subtab: "loudnorm" },
  mute_video: { nav: "audio", subtab: "mute" },
  replace_audio: { nav: "audio", subtab: "replace" },
  apply_metadata: { nav: "export", subtab: "meta" },
  convert: { nav: "export", subtab: "convert" },
  compress: { nav: "export", subtab: "compress" },
};

const TERMINAL_STEP_TYPES = new Set<PipelineStepType>(["apply_metadata", "convert", "compress"]);

const CUSTOM_PRESETS_KEY = "clipforge_custom_pipeline_presets_v1";

let stepSeq = 1;
const makeStepId = (type: PipelineStepType) => `ps_${type}_${stepSeq++}`;

function cloneParams(params: Record<string, unknown>): Record<string, unknown> {
  return JSON.parse(JSON.stringify(params)) as Record<string, unknown>;
}

function stableSig(params: Record<string, unknown>): string {
  const keys = Object.keys(params).sort();
  const ordered: Record<string, unknown> = {};
  for (const k of keys) ordered[k] = params[k];
  return JSON.stringify(ordered);
}

function loadCustomPresets(): PipelinePresetDef[] {
  try {
    const raw = localStorage.getItem(CUSTOM_PRESETS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is PipelinePresetDef =>
        typeof item === "object" &&
        item !== null &&
        typeof (item as PipelinePresetDef).id === "string" &&
        typeof (item as PipelinePresetDef).name === "string" &&
        Array.isArray((item as PipelinePresetDef).steps),
    );
  } catch {
    return [];
  }
}

export const usePipelineStore = defineStore("pipeline", () => {
  const steps = ref<PipelineStep[]>([]);
  const autoCollect = ref(true);
  const activePresetId = ref<string | null>(null);
  const customPresets = ref<PipelinePresetDef[]>(loadCustomPresets());

  // Signatures explicitly dismissed via Remove / Clear so watchers don't re-add unchanged values
  const dismissedSigs = ref<Partial<Record<PipelineStepType, string>>>({});

  // Pending navigation target when clicking "Open in section" on a step card
  const pendingNavTarget = ref<{
    nav: StudioNav;
    subtab: string;
    stepType: PipelineStepType;
    params: Record<string, unknown>;
    nonce: number;
  } | null>(null);

  const enabledSteps = computed(() => steps.value.filter((s) => s.enabled));
  const enabledCount = computed(() => enabledSteps.value.length);

  const insertOrdered = (step: PipelineStep) => {
    if (TERMINAL_STEP_TYPES.has(step.type)) {
      steps.value.push(step);
      return;
    }
    const firstTerminalIdx = steps.value.findIndex((s) => TERMINAL_STEP_TYPES.has(s.type));
    if (firstTerminalIdx === -1) {
      steps.value.push(step);
    } else {
      steps.value.splice(firstTerminalIdx, 0, step);
    }
  };

  const upsertAutoStep = (type: PipelineStepType, params: Record<string, unknown>) => {
    if (!autoCollect.value) return;
    const sig = stableSig(params);
    if (dismissedSigs.value[type] === sig) return;
    // User modified the value after dismissing — allow tracking again
    if (dismissedSigs.value[type]) {
      delete dismissedSigs.value[type];
    }
    const existing = steps.value.find((s) => s.type === type);
    if (existing) {
      existing.params = cloneParams(params);
      if (existing.source === "preset") {
        existing.source = "auto";
      }
    } else {
      insertOrdered({
        id: makeStepId(type),
        type,
        enabled: true,
        source: "auto",
        params: cloneParams(params),
      });
    }
  };

  const addManualStep = (type: PipelineStepType, params: Record<string, unknown>) => {
    delete dismissedSigs.value[type];
    const existing = steps.value.find((s) => s.type === type);
    if (existing) {
      existing.params = cloneParams(params);
      existing.enabled = true;
      existing.source = "manual";
    } else {
      insertOrdered({
        id: makeStepId(type),
        type,
        enabled: true,
        source: "manual",
        params: cloneParams(params),
      });
    }
  };

  const removeAutoStepIfReverted = (type: PipelineStepType) => {
    if (!autoCollect.value) return;
    delete dismissedSigs.value[type];
    const idx = steps.value.findIndex((s) => s.type === type && s.source === "auto");
    if (idx !== -1) {
      steps.value.splice(idx, 1);
    }
  };

  const removeStep = (id: string) => {
    const idx = steps.value.findIndex((s) => s.id === id);
    if (idx === -1) return;
    const target = steps.value[idx];
    dismissedSigs.value[target.type] = stableSig(target.params);
    steps.value.splice(idx, 1);
    if (steps.value.length === 0) activePresetId.value = null;
  };

  const toggleStep = (id: string, enabled: boolean) => {
    const target = steps.value.find((s) => s.id === id);
    if (target) target.enabled = enabled;
  };

  const reorderStep = (fromIdx: number, toIdx: number) => {
    if (
      fromIdx === toIdx ||
      fromIdx < 0 ||
      toIdx < 0 ||
      fromIdx >= steps.value.length ||
      toIdx >= steps.value.length
    ) {
      return;
    }
    const copy = [...steps.value];
    const [item] = copy.splice(fromIdx, 1);
    copy.splice(toIdx, 0, item);
    steps.value = copy;
  };

  const updateStepParams = (id: string, patch: Record<string, unknown>) => {
    const target = steps.value.find((s) => s.id === id);
    if (!target) return;
    target.params = { ...target.params, ...patch };
    delete dismissedSigs.value[target.type];
  };

  const clearSteps = () => {
    const nextDismissed: Partial<Record<PipelineStepType, string>> = { ...dismissedSigs.value };
    for (const s of steps.value) {
      nextDismissed[s.type] = stableSig(s.params);
    }
    dismissedSigs.value = nextDismissed;
    steps.value = [];
    activePresetId.value = null;
  };

  const getBuiltinPresets = (): PipelinePresetDef[] => {
    const configStore = useConfigStore();
    const hevcCodec = configStore.encoders.some((e) => e.value === "hevc_nvenc")
      ? "hevc_nvenc"
      : "libx265";
    return [
      {
        id: "telegram_50mb",
        name: "Telegram 50 MB",
        desc: "preset_telegram_desc",
        builtin: true,
        steps: [
          { type: "normalize_audio", enabled: true, params: { i: -14, tp: -1.5, lra: 11 } },
          {
            type: "compress",
            enabled: true,
            params: { codec: "libx264", preset: "medium", target_size_mb: 50, crf: 22 },
          },
        ],
      },
      {
        id: "discord_25mb",
        name: "Discord 25 MB",
        desc: "preset_discord_desc",
        builtin: true,
        steps: [
          { type: "normalize_audio", enabled: true, params: { i: -16, tp: -1.5, lra: 11 } },
          {
            type: "compress",
            enabled: true,
            params: { codec: "libx264", preset: "medium", target_size_mb: 25, crf: 22 },
          },
        ],
      },
      {
        id: "shorts_9_16",
        name: "YouTube Shorts 9:16",
        desc: "preset_shorts_desc",
        builtin: true,
        steps: [
          {
            type: "smart_blur_9_16",
            enabled: true,
            params: { width: 1080, height: 1920, blur: 20 },
          },
          { type: "normalize_audio", enabled: true, params: { i: -14, tp: -1.5, lra: 11 } },
          {
            type: "compress",
            enabled: true,
            params: { codec: "libx264", preset: "medium", target_size_mb: 0, crf: 20 },
          },
        ],
      },
      {
        id: "archive_hevc",
        name: "Archive H.265",
        desc: "preset_archive_desc",
        builtin: true,
        steps: [
          { type: "normalize_audio", enabled: true, params: { i: -16, tp: -1.5, lra: 11 } },
          {
            type: "compress",
            enabled: true,
            params: { codec: hevcCodec, preset: "medium", target_size_mb: 0, crf: 24 },
          },
        ],
      },
    ];
  };

  const applyPreset = (preset: PipelinePresetDef) => {
    dismissedSigs.value = {};
    activePresetId.value = preset.id;
    steps.value = preset.steps.map((s) => ({
      id: makeStepId(s.type),
      type: s.type,
      enabled: s.enabled,
      source: "preset",
      params: cloneParams(s.params),
    }));
  };

  const persistCustomPresets = () => {
    try {
      localStorage.setItem(CUSTOM_PRESETS_KEY, JSON.stringify(customPresets.value));
    } catch {}
  };

  const saveCustomPreset = (name: string) => {
    const clean = name.trim();
    if (!clean || steps.value.length === 0) return false;
    const id = `custom_${Date.now()}`;
    const preset: PipelinePresetDef = {
      id,
      name: clean,
      desc: "",
      builtin: false,
      steps: steps.value.map((s) => ({
        type: s.type,
        enabled: s.enabled,
        params: cloneParams(s.params),
      })),
    };
    customPresets.value.unshift(preset);
    activePresetId.value = id;
    persistCustomPresets();
    return true;
  };

  const deleteCustomPreset = (id: string) => {
    customPresets.value = customPresets.value.filter((p) => p.id !== id);
    if (activePresetId.value === id) activePresetId.value = null;
    persistCustomPresets();
  };

  const openStepInSection = (step: PipelineStep) => {
    const route = STEP_ROUTE_MAP[step.type];
    const appStore = useAppStore();
    pendingNavTarget.value = {
      nav: route.nav,
      subtab: route.subtab,
      stepType: step.type,
      params: cloneParams(step.params),
      nonce: Date.now(),
    };
    appStore.activeNav = route.nav;
  };

  const consumePendingFor = (nav: StudioNav) => {
    const target = pendingNavTarget.value;
    if (!target || target.nav !== nav) return null;
    pendingNavTarget.value = null;
    return target;
  };

  const buildPayload = (): Record<string, unknown> => {
    const configStore = useConfigStore();
    const queueStore = useQueueStore();
    const presetName = activePresetId.value || "pipeline";
    return {
      preset_name: presetName,
      duration: queueStore.selectedMediaInfo?.duration || 0,
      steps: enabledSteps.value.map((s) => ({
        type: s.type,
        enabled: true,
        params: cloneParams(s.params),
      })),
      output_dir: configStore.config.output_dir || undefined,
    };
  };

  const runPipeline = async () => {
    const queueStore = useQueueStore();
    if (!queueStore.activeFilePath) return { ok: false, reason: "no_file" as const };
    if (enabledCount.value === 0) return { ok: false, reason: "no_steps" as const };
    await apiClient.startOperation("pipeline", queueStore.activeFilePath, buildPayload());
    return { ok: true as const };
  };

  const runPipelineBatch = async () => {
    const queueStore = useQueueStore();
    if (queueStore.fileQueue.length === 0) return { ok: false, reason: "empty_queue" as const };
    if (enabledCount.value === 0) return { ok: false, reason: "no_steps" as const };
    const paths = queueStore.fileQueue.map((f) => f.path);
    await apiClient.startBatch("pipeline", paths, buildPayload());
    return { ok: true as const };
  };

  return {
    steps,
    autoCollect,
    activePresetId,
    customPresets,
    pendingNavTarget,
    enabledSteps,
    enabledCount,
    upsertAutoStep,
    addManualStep,
    removeAutoStepIfReverted,
    removeStep,
    toggleStep,
    reorderStep,
    updateStepParams,
    clearSteps,
    getBuiltinPresets,
    applyPreset,
    saveCustomPreset,
    deleteCustomPreset,
    openStepInSection,
    consumePendingFor,
    buildPayload,
    runPipeline,
    runPipelineBatch,
  };
});
