<template>
  <div style="display:flex; flex-direction:column; gap:16px;">
    <!-- Header Controls & Live Chain -->
    <div class="studio-panel">
      <div class="panel-header" style="flex-wrap:wrap; gap:10px;">
        <div style="display:flex; align-items:center; gap:8px;">
          <span>{{ t("pipeline_steps_title") }}</span>
          <n-tag size="small" :type="pipelineStore.enabledCount > 0 ? 'success' : 'default'" round>
            {{ pipelineStore.enabledCount }} / {{ pipelineStore.steps.length }}
          </n-tag>
          <n-tag size="small" type="info">{{ t("pipeline_single_pass_badge") }}</n-tag>
        </div>
        <div style="display:flex; align-items:center; gap:12px; flex-wrap:wrap;">
          <div style="display:flex; align-items:center; gap:6px;">
            <n-switch v-model:value="pipelineStore.autoCollect" size="small" />
            <span style="font-size:12px; color:var(--text-muted);">{{ t("pipeline_auto_collect") }}</span>
          </div>
          <n-button
            size="tiny"
            secondary
            :disabled="pipelineStore.steps.length === 0"
            @click="pipelineStore.clearSteps()"
          >
            {{ t("pipeline_clear") }}
          </n-button>
        </div>
      </div>

      <p style="font-size:12px; color:var(--text-sub); margin:0 0 12px 0;">
        {{ t("pipeline_auto_hint") }}
      </p>

      <!-- Empty State -->
      <div v-if="pipelineStore.steps.length === 0" class="pipeline-empty">
        <div style="font-size:13px; color:var(--text-muted);">{{ t("pipeline_empty_title") }}</div>
        <div style="font-size:11.5px; color:var(--text-sub); margin-top:4px;">
          {{ t("pipeline_empty_desc") }}
        </div>
      </div>

      <!-- Ordered Step Cards -->
      <div v-else ref="listRef" class="pipeline-list" :class="{ 'is-reordering': dragFromIdx !== -1 }">
        <div
          v-for="(step, idx) in pipelineStore.steps"
          :key="step.id"
          class="pipeline-step-card"
          :class="{
            'is-disabled': !step.enabled,
            'is-dragging': dragFromIdx === idx,
            'is-drop-before': dragFromIdx !== -1 && dragOverIdx === idx && idx < dragFromIdx,
            'is-drop-after': dragFromIdx !== -1 && dragOverIdx === idx && idx > dragFromIdx,
          }"
          :style="dragFromIdx === idx ? { transform: `translateY(${dragOffsetY}px)` } : undefined"
        >
          <div class="pipeline-step-top" @pointerdown="onStepPointerDown($event, idx)">
            <div style="display:flex; align-items:center; gap:10px; min-width:0; flex:1;">
              <span class="pipeline-drag-handle" :title="t('pipeline_drag_hint')">
                <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor">
                  <circle cx="5.5" cy="3.5" r="1.2" />
                  <circle cx="10.5" cy="3.5" r="1.2" />
                  <circle cx="5.5" cy="8" r="1.2" />
                  <circle cx="10.5" cy="8" r="1.2" />
                  <circle cx="5.5" cy="12.5" r="1.2" />
                  <circle cx="10.5" cy="12.5" r="1.2" />
                </svg>
              </span>
              <n-checkbox
                :checked="step.enabled"
                @update:checked="(v) => pipelineStore.toggleStep(step.id, v)"
              />
              <span class="pipeline-step-index">{{ idx + 1 }}</span>
              <span class="pipeline-step-name">{{ stepTitle(step.type) }}</span>
              <n-tag size="tiny" :type="sourceTagType(step.source)" round>
                {{ sourceLabel(step.source) }}
              </n-tag>
              <span class="pipeline-step-summary">{{ stepSummary(step) }}</span>
            </div>

            <div class="pipeline-step-actions">
              <n-button
                size="tiny"
                quaternary
                @click="toggleExpand(step.id)"
              >
                {{ expandedIds.has(step.id) ? t("pipeline_hide") : t("pipeline_edit") }}
              </n-button>
              <n-button
                size="tiny"
                secondary
                @click="pipelineStore.openStepInSection(step)"
              >
                {{ t("pipeline_open_section") }} ↗
              </n-button>
              <n-button
                size="tiny"
                quaternary
                type="error"
                @click="pipelineStore.removeStep(step.id)"
              >
                ✕
              </n-button>
            </div>
          </div>

          <!-- Inline Editor -->
          <div v-if="expandedIds.has(step.id)" class="pipeline-inline-editor">
            <template v-if="step.type === 'trim'">
              <span class="field-inline-label">{{ t("time_start_label") }}</span>
              <n-input-number
                :value="Number(step.params.start ?? 0)"
                :min="0"
                :step="0.5"
                size="small"
                style="width:110px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { start: v ?? 0 })"
              />
              <span>→</span>
              <n-input-number
                :value="Number(step.params.end ?? 60)"
                :min="0.1"
                :step="0.5"
                size="small"
                style="width:110px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { end: v ?? 0.1 })"
              />
              <span style="font-size:12px; color:var(--text-muted);">{{ t("sec_unit") }}</span>
            </template>

            <template v-else-if="step.type === 'change_speed'">
              <span class="field-inline-label">{{ t("pstep_speed") }}</span>
              <n-input-number
                :value="Number(step.params.speed ?? 1)"
                :min="0.25"
                :max="8"
                :step="0.25"
                size="small"
                style="width:100px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { speed: v ?? 1 })"
              />
              <n-select
                :value="String(step.params.audio_mode ?? 'sync')"
                :options="speedAudioOptions"
                size="small"
                style="width:170px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { audio_mode: v })"
              />
              <n-checkbox
                :checked="Boolean(step.params.keep_pitch ?? true)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { keep_pitch: v })"
              >
                {{ t("pitch_preserve_title") }}
              </n-checkbox>
            </template>

            <template v-else-if="step.type === 'reverse'">
              <n-select
                :value="String(step.params.mode ?? 'reverse')"
                :options="reverseModeOptions"
                size="small"
                style="width:200px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { mode: v })"
              />
              <n-checkbox
                :checked="Boolean(step.params.mute ?? false)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { mute: v })"
              >
                {{ t("reverse_mute_label") }}
              </n-checkbox>
            </template>

            <template v-else-if="step.type === 'rotate'">
              <n-select
                :value="Number(step.params.angle ?? 0)"
                :options="rotateOptions"
                size="small"
                style="width:100px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { angle: v })"
              />
              <n-checkbox
                :checked="Boolean(step.params.hflip)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { hflip: v })"
              >
                hflip
              </n-checkbox>
              <n-checkbox
                :checked="Boolean(step.params.vflip)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { vflip: v })"
              >
                vflip
              </n-checkbox>
            </template>

            <template v-else-if="step.type === 'crop'">
              <span class="field-inline-label">W×H</span>
              <n-input-number
                :value="Number(step.params.width ?? 1280)"
                :min="16"
                :step="2"
                size="small"
                style="width:95px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { width: v ?? 16 })"
              />
              <n-input-number
                :value="Number(step.params.height ?? 720)"
                :min="16"
                :step="2"
                size="small"
                style="width:95px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { height: v ?? 16 })"
              />
              <span class="field-inline-label">X/Y</span>
              <n-input-number
                :value="Number(step.params.x ?? 0)"
                :min="0"
                size="small"
                style="width:85px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { x: v ?? 0 })"
              />
              <n-input-number
                :value="Number(step.params.y ?? 0)"
                :min="0"
                size="small"
                style="width:85px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { y: v ?? 0 })"
              />
            </template>

            <template v-else-if="step.type === 'resize'">
              <n-input-number
                :value="Number(step.params.width ?? 1280)"
                :min="120"
                :step="2"
                size="small"
                style="width:100px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { width: v ?? 1280 })"
              />
              <span>×</span>
              <n-input-number
                :value="Number(step.params.height ?? 720)"
                :min="120"
                :step="2"
                size="small"
                style="width:100px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { height: v ?? 720 })"
              />
              <n-checkbox
                :checked="Boolean(step.params.keep_aspect ?? true)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { keep_aspect: v })"
              >
                aspect
              </n-checkbox>
            </template>

            <template v-else-if="step.type === 'change_fps'">
              <n-input-number
                :value="Number(step.params.fps ?? 30)"
                :min="1"
                :max="240"
                size="small"
                style="width:100px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { fps: v ?? 30 })"
              />
              <span style="font-size:12px; color:var(--text-muted);">FPS</span>
            </template>

            <template v-else-if="step.type === 'smart_blur_9_16'">
              <n-input-number
                :value="Number(step.params.width ?? 1080)"
                :min="240"
                :step="2"
                size="small"
                style="width:95px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { width: v ?? 1080 })"
              />
              <span>×</span>
              <n-input-number
                :value="Number(step.params.height ?? 1920)"
                :min="240"
                :step="2"
                size="small"
                style="width:95px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { height: v ?? 1920 })"
              />
              <span class="field-inline-label">blur</span>
              <n-slider
                :value="Number(step.params.blur ?? 20)"
                :min="5"
                :max="60"
                style="width:120px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { blur: v })"
              />
            </template>

            <template v-else-if="step.type === 'add_watermark'">
              <n-button size="tiny" secondary @click="pickWatermarkFor(step.id)">
                {{ t("select_watermark") }}
              </n-button>
              <span class="field-inline-label">opacity</span>
              <n-input-number
                :value="Number(step.params.opacity ?? 80)"
                :min="5"
                :max="100"
                size="small"
                style="width:85px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { opacity: v ?? 80 })"
              />
              <span class="field-inline-label">size</span>
              <n-input-number
                :value="Number(step.params.size ?? 20)"
                :min="5"
                :max="80"
                size="small"
                style="width:85px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { size: v ?? 20 })"
              />
            </template>

            <template v-else-if="step.type === 'add_text_overlay'">
              <n-input
                :value="String(step.params.text ?? '')"
                size="small"
                style="max-width:240px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { text: v })"
              />
              <n-input-number
                :value="Number(step.params.fontsize ?? 32)"
                :min="12"
                :max="140"
                size="small"
                style="width:85px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { fontsize: v ?? 32 })"
              />
              <n-checkbox
                :checked="Boolean(step.params.use_box ?? true)"
                @update:checked="(v) => pipelineStore.updateStepParams(step.id, { use_box: v })"
              >
                box
              </n-checkbox>
            </template>

            <template v-else-if="step.type === 'normalize_audio'">
              <n-select
                :value="Number(step.params.i ?? -14)"
                :options="lufsOptions"
                size="small"
                style="width:140px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { i: v })"
              />
            </template>

            <template v-else-if="step.type === 'compress'">
              <n-select
                :value="String(step.params.codec ?? 'libx264')"
                :options="codecOptions"
                size="small"
                style="width:185px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { codec: v })"
              />
              <span class="field-inline-label">MB (0=CRF)</span>
              <n-input-number
                :value="Number(step.params.target_size_mb ?? 0)"
                :min="0"
                :max="4000"
                :step="5"
                size="small"
                style="width:95px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { target_size_mb: v ?? 0 })"
              />
              <span class="field-inline-label">CRF</span>
              <n-input-number
                :value="Number(step.params.crf ?? 22)"
                :min="16"
                :max="38"
                size="small"
                style="width:80px;"
                :disabled="Number(step.params.target_size_mb ?? 0) > 0"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { crf: v ?? 22 })"
              />
            </template>

            <template v-else-if="step.type === 'convert'">
              <n-select
                :value="String(step.params.format ?? 'mp4')"
                :options="containerOptions"
                size="small"
                style="width:140px;"
                @update:value="(v) => pipelineStore.updateStepParams(step.id, { format: v })"
              />
            </template>

            <template v-else>
              <span style="font-size:12px; color:var(--text-sub);">
                {{ t("pipeline_inline_open_hint") }}
              </span>
            </template>
          </div>
        </div>
      </div>

      <!-- Run Actions & Save as Preset -->
      <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:10px; margin-top:16px;">
        <n-flex :size="10">
          <n-button
            type="primary"
            :disabled="pipelineStore.enabledCount === 0"
            @click="handleRun"
          >
            {{ t("btn_run_pipeline") }}
          </n-button>
          <n-button
            secondary
            :disabled="pipelineStore.enabledCount === 0"
            @click="handleRunBatch"
          >
            {{ t("btn_run_pipeline_queue") }}
          </n-button>
        </n-flex>

        <div style="display:flex; align-items:center; gap:8px;">
          <n-input
            v-model:value="newPresetName"
            :placeholder="t('pipeline_save_placeholder')"
            size="small"
            style="width:190px;"
            @keyup.enter="handleSavePreset"
          />
          <n-button
            size="small"
            secondary
            :disabled="pipelineStore.steps.length === 0 || !newPresetName.trim()"
            @click="handleSavePreset"
          >
            {{ t("pipeline_save_preset") }}
          </n-button>
        </div>
      </div>
    </div>

    <!-- Built-in & Custom Presets -->
    <div class="studio-panel">
      <div class="panel-header">
        <span>{{ t("pipeline_presets_title") }}</span>
      </div>
      <div class="pipeline-presets-grid">
        <div
          v-for="preset in allPresets"
          :key="preset.id"
          class="pipeline-preset-btn"
          :class="{ 'is-active': pipelineStore.activePresetId === preset.id }"
          @click="applyPreset(preset)"
        >
          <div style="display:flex; justify-content:space-between; align-items:center; gap:6px; width:100%;">
            <span class="pipeline-preset-name">{{ preset.name }}</span>
            <button
              v-if="!preset.builtin"
              class="preset-del-btn"
              :title="t('delete')"
              @click.stop="pipelineStore.deleteCustomPreset(preset.id)"
            >
              ✕
            </button>
          </div>
          <span class="pipeline-preset-desc">
            {{ preset.builtin ? t(preset.desc) : `${preset.steps.length} ${t("pipeline_steps_count")}` }}
          </span>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onUnmounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import {
  NButton,
  NCheckbox,
  NFlex,
  NInput,
  NInputNumber,
  NSelect,
  NSlider,
  NSwitch,
  NTag,
  useMessage,
} from "naive-ui";
import { apiClient } from "@/api/client";
import { useConfigStore } from "@/stores/config";
import {
  usePipelineStore,
  type PipelinePresetDef,
  type PipelineStep,
  type PipelineStepSource,
  type PipelineStepType,
} from "@/stores/pipeline";

const { t } = useI18n();
const message = useMessage();
const configStore = useConfigStore();
const pipelineStore = usePipelineStore();

const newPresetName = ref("");
const expandedIds = ref<Set<string>>(new Set());
const listRef = ref<HTMLElement | null>(null);
const dragFromIdx = ref(-1);
const dragOverIdx = ref(-1);
const dragStartY = ref(0);
const dragOffsetY = ref(0);

const onPointerMove = (e: PointerEvent) => {
  if (dragFromIdx.value === -1 || !listRef.value) return;
  dragOffsetY.value = e.clientY - dragStartY.value;

  const cards = Array.from(listRef.value.querySelectorAll<HTMLElement>(".pipeline-step-card"));
  let targetIdx = dragFromIdx.value;
  for (let i = 0; i < cards.length; i++) {
    const rect = cards[i].getBoundingClientRect();
    const midY = rect.top + rect.height / 2;
    if (e.clientY >= rect.top && e.clientY <= rect.bottom) {
      targetIdx = i;
      break;
    }
    if (i === 0 && e.clientY < midY) {
      targetIdx = 0;
      break;
    }
    if (i === cards.length - 1 && e.clientY > midY) {
      targetIdx = cards.length - 1;
      break;
    }
  }
  dragOverIdx.value = targetIdx;
};

const stopDrag = () => {
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", onPointerUp);
  window.removeEventListener("pointercancel", onPointerUp);
};

const onPointerUp = () => {
  stopDrag();
  if (dragFromIdx.value !== -1 && dragOverIdx.value !== -1 && dragFromIdx.value !== dragOverIdx.value) {
    pipelineStore.reorderStep(dragFromIdx.value, dragOverIdx.value);
  }
  dragFromIdx.value = -1;
  dragOverIdx.value = -1;
  dragOffsetY.value = 0;
};

const onStepPointerDown = (e: PointerEvent, idx: number) => {
  if (e.button !== 0 || pipelineStore.steps.length < 2) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest("button, input, .n-checkbox, .pipeline-step-actions")) return;
  e.preventDefault();
  dragFromIdx.value = idx;
  dragOverIdx.value = idx;
  dragStartY.value = e.clientY;
  dragOffsetY.value = 0;
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", onPointerUp);
  window.addEventListener("pointercancel", onPointerUp);
};

onUnmounted(() => {
  stopDrag();
});

const toggleExpand = (id: string) => {
  const next = new Set(expandedIds.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  expandedIds.value = next;
};

const allPresets = computed<PipelinePresetDef[]>(() => [
  ...pipelineStore.customPresets,
  ...pipelineStore.getBuiltinPresets(),
]);

const codecOptions = computed(() =>
  configStore.encoders.map((e) => ({ label: e.label, value: e.value })),
);

const rotateOptions = [
  { label: "0°", value: 0 },
  { label: "90°", value: 90 },
  { label: "180°", value: 180 },
  { label: "270°", value: 270 },
];

const lufsOptions = [
  { label: "-14 LUFS", value: -14 },
  { label: "-16 LUFS", value: -16 },
  { label: "-23 LUFS", value: -23 },
  { label: "-24 LUFS", value: -24 },
];

const speedAudioOptions = computed(() => [
  { label: t("audio_mode_sync"), value: "sync" },
  { label: t("audio_mode_original"), value: "keep_original" },
  { label: t("audio_mode_mute"), value: "mute" },
]);

const reverseModeOptions = computed(() => [
  { label: t("mode_reverse"), value: "reverse" },
  { label: t("mode_boomerang"), value: "boomerang" },
]);

const containerOptions = [
  { label: "MP4", value: "mp4" },
  { label: "MKV", value: "mkv" },
  { label: "WEBM", value: "webm" },
];

const sourceTagType = (source: PipelineStepSource) => {
  if (source === "auto") return "success";
  if (source === "preset") return "warning";
  return "info";
};

const sourceLabel = (source: PipelineStepSource) => {
  if (source === "auto") return t("pipeline_source_auto");
  if (source === "preset") return t("pipeline_source_preset");
  return t("pipeline_source_manual");
};

const stepTitle = (type: PipelineStepType): string => {
  const map: Record<PipelineStepType, string> = {
    trim: t("pipeline_step_trim"),
    multi_trim: t("pstep_multi_trim"),
    reverse: t("sub_trim_reverse"),
    change_speed: t("pstep_speed"),
    crop: t("pstep_crop"),
    resize: t("sub_geom_resize"),
    rotate: t("pipeline_step_geom"),
    change_fps: t("sub_geom_fps"),
    smart_blur_9_16: t("pipeline_step_shorts"),
    add_watermark: t("pipeline_step_wm"),
    add_text_overlay: t("pipeline_step_text"),
    add_timestamp: t("pstep_timestamp"),
    blur_video: t("pstep_blur"),
    overlay: "PiP Overlay",
    normalize_audio: t("pipeline_audio_norm"),
    mute_video: t("pipeline_audio_mute"),
    replace_audio: t("pstep_replace_audio"),
    apply_metadata: t("pstep_meta"),
    convert: t("sub_export_convert"),
    compress: t("sub_export_compress"),
  };
  return map[type] || type;
};

const stepSummary = (step: PipelineStep): string => {
  const p = step.params;
  switch (step.type) {
    case "trim":
      return `${p.start ?? 0}s → ${p.end ?? 0}s${p.accurate ? " (точн.)" : ""}`;
    case "multi_trim": {
      const segs = Array.isArray(p.segments) ? p.segments.length : 0;
      return `${p.mode === "cut" ? "cut" : "keep"} • ${segs} ${t("multi_trim_count")}`;
    }
    case "reverse":
      return `${p.mode === "boomerang" ? t("mode_boomerang") : t("mode_reverse")}${p.mute ? " • mute" : ""}`;
    case "change_speed":
      return `${p.speed ?? 1}× • ${p.audio_mode ?? "sync"}`;
    case "crop":
      return `${p.width ?? 0}×${p.height ?? 0} (${p.x ?? 0}, ${p.y ?? 0})`;
    case "resize":
      return `${p.width ?? 0}×${p.height ?? 0}`;
    case "rotate": {
      const parts: string[] = [];
      if (Number(p.angle ?? 0) !== 0) parts.push(`${p.angle}°`);
      if (p.hflip) parts.push("hflip");
      if (p.vflip) parts.push("vflip");
      return parts.join(" + ") || "0°";
    }
    case "change_fps":
      return `${p.fps ?? 30} FPS`;
    case "smart_blur_9_16":
      return `${p.width ?? 1080}×${p.height ?? 1920} • blur ${p.blur ?? 20}`;
    case "add_watermark": {
      const fname = String(p.watermark_file ?? "").split(/[\\/]/).pop() || "—";
      return `${fname} • ${p.opacity ?? 80}% • ${p.size ?? 20}%`;
    }
    case "add_text_overlay":
      return `"${String(p.text ?? "").slice(0, 28)}" • ${p.fontsize ?? 32}px`;
    case "add_timestamp":
      return `${p.format ?? "%Y-%m-%d %H:%M:%S"}`;
    case "blur_video":
      return `${p.effect ?? "blur"} ${p.w ?? 0}×${p.h ?? 0} @ ${p.intensity ?? 50}%`;
    case "overlay": {
      const fname = String(p.pip_file ?? "").split(/[\\/]/).pop() || "—";
      return `${fname} • ${p.scale ?? 30}%`;
    }
    case "normalize_audio":
      return `${p.i ?? -14} LUFS`;
    case "mute_video":
      return "-an";
    case "replace_audio":
      return String(p.audio_file ?? "").split(/[\\/]/).pop() || "—";
    case "apply_metadata":
      return [p.title, p.artist].filter(Boolean).join(" — ") || "tags";
    case "convert":
      return String(p.format ?? "mp4").toUpperCase();
    case "compress": {
      const mb = Number(p.target_size_mb ?? 0);
      return `${p.codec ?? "libx264"} • ${mb > 0 ? `${mb} MB` : `CRF ${p.crf ?? 22}`}`;
    }
    default:
      return "";
  }
};

const pickWatermarkFor = async (id: string) => {
  const f = await apiClient.selectWatermarkFile();
  if (f) pipelineStore.updateStepParams(id, { watermark_file: f });
};

const applyPreset = (preset: PipelinePresetDef) => {
  pipelineStore.applyPreset(preset);
  message.success(`${t("preset_label")} ${preset.name}`);
};

const handleSavePreset = () => {
  if (pipelineStore.saveCustomPreset(newPresetName.value)) {
    message.success(t("pipeline_preset_saved"));
    newPresetName.value = "";
  }
};

const handleRun = async () => {
  const res = await pipelineStore.runPipeline();
  if (!res.ok) {
    if (res.reason === "no_file") message.warning(t("msg_select_first"));
    else message.warning(t("pipeline_empty_warn"));
  }
};

const handleRunBatch = async () => {
  const res = await pipelineStore.runPipelineBatch();
  if (!res.ok) {
    if (res.reason === "empty_queue") message.warning(t("msg_queue_empty_batch"));
    else message.warning(t("pipeline_empty_warn"));
  }
};
</script>
