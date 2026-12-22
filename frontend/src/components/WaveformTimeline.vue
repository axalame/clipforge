<template>
  <div class="waveform-box">
    <div class="waveform-head">
      <span class="waveform-title">{{ t("waveform_title") }}</span>
      <span v-if="isLoading" class="waveform-meta">{{ t("waveform_loading") }}</span>
      <span v-else-if="peaks.length > 0 && duration > 0" class="waveform-meta">
        {{ formatTime(currentTime) }} / {{ formatTime(duration) }}
      </span>
      <span v-else class="waveform-meta">{{ t("waveform_empty") }}</span>
    </div>

    <div
      ref="trackRef"
      class="waveform-track"
      @click="onTrackClick"
    >
      <!-- Highlighted ranges (trim keep or multi-trim/cutout) -->
      <div
        v-for="(seg, idx) in highlightStyles"
        :key="idx"
        class="waveform-region"
        :class="seg.kind"
        :style="{ left: seg.left, width: seg.width }"
      />

      <!-- Peak bars -->
      <div class="waveform-bars">
        <span
          v-for="(p, idx) in peaks"
          :key="idx"
          class="waveform-bar"
          :class="{ 'is-played': isBarPlayed(idx) }"
          :style="{ height: Math.max(6, Math.round(p * 100)) + '%' }"
        />
      </div>

      <!-- Playhead cursor -->
      <div
        v-if="duration > 0"
        class="waveform-playhead"
        :style="{ left: playheadLeft }"
      />
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";

export interface WaveformSegment {
  start: number;
  end: number;
  kind?: "keep" | "cut";
}

const props = withDefaults(
  defineProps<{
    filePath: string;
    duration: number;
    currentTime?: number;
    segments?: WaveformSegment[];
  }>(),
  {
    currentTime: 0,
    segments: () => [],
  },
);

const emit = defineEmits<{
  (e: "seek", time: number): void;
}>();

const { t } = useI18n();
const trackRef = ref<HTMLElement | null>(null);
const peaks = ref<number[]>([]);
const isLoading = ref(false);

const fetchWaveform = async (path: string) => {
  if (!path) {
    peaks.value = [];
    return;
  }
  isLoading.value = true;
  try {
    const res = await fetch(`/waveform?path=${encodeURIComponent(path)}&samples=160`);
    if (res.ok) {
      const data = (await res.json()) as { ok?: boolean; peaks?: number[] };
      peaks.value = Array.isArray(data.peaks) ? data.peaks : [];
    } else {
      peaks.value = [];
    }
  } catch {
    peaks.value = [];
  } finally {
    isLoading.value = false;
  }
};

watch(
  () => props.filePath,
  (p) => {
    fetchWaveform(p);
  },
  { immediate: true },
);

const playheadLeft = computed(() => {
  if (props.duration <= 0) return "0%";
  const pct = Math.max(0, Math.min(100, (props.currentTime / props.duration) * 100));
  return `${pct.toFixed(2)}%`;
});

const highlightStyles = computed(() => {
  if (props.duration <= 0) return [];
  return props.segments
    .filter((s) => s.end > s.start)
    .map((s) => {
      const startPct = Math.max(0, Math.min(100, (s.start / props.duration) * 100));
      const endPct = Math.max(startPct, Math.min(100, (s.end / props.duration) * 100));
      return {
        left: `${startPct}%`,
        width: `${Math.max(0.5, endPct - startPct)}%`,
        kind: s.kind === "cut" ? "is-cut" : "is-keep",
      };
    });
});

const isBarPlayed = (idx: number) => {
  if (props.duration <= 0 || peaks.value.length === 0) return false;
  const barRatio = idx / peaks.value.length;
  return barRatio <= props.currentTime / props.duration;
};

const onTrackClick = (e: MouseEvent) => {
  if (!trackRef.value || props.duration <= 0) return;
  const rect = trackRef.value.getBoundingClientRect();
  const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
  emit("seek", Math.round(ratio * props.duration * 1000) / 1000);
};

const formatTime = (secs: number) => {
  const s = Math.max(0, secs);
  const m = Math.floor(s / 60);
  const rem = (s % 60).toFixed(1).padStart(4, "0");
  return `${String(m).padStart(2, "0")}:${rem}`;
};
</script>
