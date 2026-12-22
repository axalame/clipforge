<template>
  <div v-if="pipelineStore.enabledCount > 0 && appStore.activeNav !== 'pipeline'" class="pipeline-strip">
    <div class="pipeline-strip-left" @click="appStore.activeNav = 'pipeline'">
      <n-tag size="tiny" type="success" round>
        {{ pipelineStore.enabledCount }}
      </n-tag>
      <span class="pipeline-strip-label">{{ t("pipeline_strip_title") }}:</span>
      <span class="pipeline-strip-summary">{{ summaryLine }}</span>
    </div>
    <div class="pipeline-strip-actions">
      <n-button size="tiny" secondary @click="appStore.activeNav = 'pipeline'">
        {{ t("pipeline_strip_edit") }}
      </n-button>
      <n-button size="tiny" type="primary" @click="handleRun">
        {{ t("pipeline_strip_run") }}
      </n-button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { NButton, NTag, useMessage } from "naive-ui";
import { useAppStore } from "@/stores/app";
import { usePipelineStore, type PipelineStep } from "@/stores/pipeline";

const { t } = useI18n();
const message = useMessage();
const appStore = useAppStore();
const pipelineStore = usePipelineStore();

const stepShortName = (step: PipelineStep): string => {
  switch (step.type) {
    case "trim":
      return t("pstep_trim");
    case "multi_trim":
      return t("pstep_multi_trim");
    case "reverse":
      return step.params.mode === "boomerang" ? t("mode_boomerang") : t("pstep_reverse");
    case "change_speed":
      return `${t("pstep_speed")} ${step.params.speed}×`;
    case "crop":
      return t("pstep_crop");
    case "resize":
      return `${step.params.width}×${step.params.height}`;
    case "rotate":
      return t("pstep_rotate");
    case "change_fps":
      return `${step.params.fps} FPS`;
    case "smart_blur_9_16":
      return "9:16 Blur";
    case "add_watermark":
      return t("pstep_watermark");
    case "add_text_overlay":
      return t("pstep_text");
    case "add_timestamp":
      return t("pstep_timestamp");
    case "blur_video":
      return t("pstep_blur");
    case "overlay":
      return "PiP";
    case "normalize_audio":
      return `${step.params.i ?? -14} LUFS`;
    case "mute_video":
      return t("pstep_mute");
    case "replace_audio":
      return t("pstep_replace_audio");
    case "apply_metadata":
      return t("pstep_meta");
    case "convert":
      return String(step.params.format || "mp4").toUpperCase();
    case "compress": {
      const mb = Number(step.params.target_size_mb || 0);
      return mb > 0 ? `${mb} MB` : `CRF ${step.params.crf ?? 22}`;
    }
    default:
      return step.type;
  }
};

const summaryLine = computed(() =>
  pipelineStore.enabledSteps.map((s) => stepShortName(s)).join(" → "),
);

const handleRun = async () => {
  const res = await pipelineStore.runPipeline();
  if (!res.ok) {
    if (res.reason === "no_file") message.warning(t("msg_select_first"));
    else message.warning(t("pipeline_empty_warn"));
  }
};
</script>
