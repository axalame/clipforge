<template>
  <div class="compare-card">
    <div class="compare-head">
      <span class="compare-title">{{ t("compare_title") }}</span>
      <span class="compare-hint">{{ beforeLabel }} ↔ {{ afterLabel }}</span>
    </div>

    <div
      ref="boxRef"
      class="compare-stage"
      @mousedown="onDragStart"
      @mousemove="onDragMove"
      @mouseup="onDragEnd"
      @mouseleave="onDragEnd"
    >
      <!-- After (right / background) -->
      <img v-if="afterSrc" :src="afterSrc" class="compare-img" draggable="false" />

      <!-- Before (left / clipped overlay) -->
      <div class="compare-before-wrap" :style="{ clipPath: `inset(0 ${100 - splitPct}% 0 0)` }">
        <img v-if="beforeSrc" :src="beforeSrc" class="compare-img" draggable="false" />
      </div>

      <span class="compare-badge is-left">{{ beforeLabel }}</span>
      <span class="compare-badge is-right">{{ afterLabel }}</span>

      <!-- Vertical handle -->
      <div class="compare-divider" :style="{ left: splitPct + '%' }">
        <span class="compare-knob">↔</span>
      </div>
    </div>

    <div class="compare-controls">
      <n-slider v-model:value="splitPct" :min="0" :max="100" :step="1" style="flex:1;" />
      <n-button size="tiny" secondary @click="refreshPreview">{{ t("compare_refresh") }}</n-button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { NButton, NSlider } from "naive-ui";

const props = withDefaults(
  defineProps<{
    filePath: string;
    timestamp?: number;
    mode: "compress" | "blur" | "shorts" | "hflip" | "vflip";
    val?: number;
    beforeLabel?: string;
    afterLabel?: string;
  }>(),
  {
    timestamp: 1.0,
    val: 23,
    beforeLabel: "ДО",
    afterLabel: "ПОСЛЕ",
  },
);

const { t } = useI18n();
const boxRef = ref<HTMLElement | null>(null);
const splitPct = ref(50);
const isDragging = ref(false);
const nonce = ref(1);

const beforeSrc = computed(() => {
  if (!props.filePath) return "";
  return `/compare-frame?path=${encodeURIComponent(props.filePath)}&t=${props.timestamp.toFixed(2)}&mode=original&n=${nonce.value}`;
});

const afterSrc = computed(() => {
  if (!props.filePath) return "";
  return `/compare-frame?path=${encodeURIComponent(props.filePath)}&t=${props.timestamp.toFixed(2)}&mode=${props.mode}&val=${props.val}&n=${nonce.value}`;
});

const refreshPreview = () => {
  nonce.value += 1;
};

watch(
  () => [props.filePath, props.mode, props.val, props.timestamp],
  () => {
    refreshPreview();
  },
);

const updateFromClientX = (clientX: number) => {
  if (!boxRef.value) return;
  const rect = boxRef.value.getBoundingClientRect();
  const pct = ((clientX - rect.left) / rect.width) * 100;
  splitPct.value = Math.round(Math.max(0, Math.min(100, pct)));
};

const onDragStart = (e: MouseEvent) => {
  isDragging.value = true;
  updateFromClientX(e.clientX);
};
const onDragMove = (e: MouseEvent) => {
  if (!isDragging.value) return;
  updateFromClientX(e.clientX);
};
const onDragEnd = () => {
  isDragging.value = false;
};
</script>
