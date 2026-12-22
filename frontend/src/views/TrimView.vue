<template>
  <div style="display:flex; flex-direction:column; gap:16px;">
    <!-- Subtabs Navigation -->
    <div class="studio-subtabs">
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'trim' }" @click="subTrim = 'trim'">{{ t('sub_trim_cut') }}</button>
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'multi' }" @click="subTrim = 'multi'">{{ t('sub_trim_multi') }}</button>
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'reverse' }" @click="subTrim = 'reverse'">{{ t('sub_trim_reverse') }}</button>
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'split' }" @click="subTrim = 'split'">{{ t('sub_trim_split') }}</button>
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'speed' }" @click="subTrim = 'speed'">{{ t('sub_trim_speed') }}</button>
      <button class="subtab-btn" :class="{ 'is-active': subTrim === 'merge' }" @click="subTrim = 'merge'">{{ t('sub_trim_merge') }}</button>
    </div>

    <!-- 1. Trim Form with Live Video Player & Time Markers -->
    <div v-if="subTrim === 'trim'" style="display:flex; flex-direction:column; gap:16px;">
      <div class="interactive-stage-card" style="padding:14px;">
        <div class="stage-header">
          <div style="display:flex; align-items:center; gap:8px;">
            <span class="stage-title">{{ t('trim_preview_title') }}</span>
            <n-tag v-if="queueStore.activeVideoSrc" size="tiny" type="success" round>{{ t('player_ready') }}</n-tag>
            <n-tag v-else size="tiny" type="warning" round>{{ t('no_file_chosen') }}</n-tag>
          </div>
          <div style="font-size:11px; color:var(--text-sub);">
            {{ t('trim_hint') }}
          </div>
        </div>

        <div style="width:100%; aspect-ratio:16/9; max-height:360px; background:#000; border-radius:6px; overflow:hidden; position:relative; display:flex; align-items:center; justify-content:center; border:1px solid rgba(255,255,255,0.12);">
          <video
            v-show="queueStore.activeVideoSrc && !queueStore.hasVideoError"
            id="trim-preview-video"
            :src="queueStore.activeVideoSrc"
            :poster="queueStore.activeFrameSrc"
            controls
            playsinline
            style="width:100%; height:100%; object-fit:contain;"
            @timeupdate="onTrimVideoTimeUpdate"
            @seeked="onTrimVideoTimeUpdate"
            @loadedmetadata="onTrimVideoTimeUpdate"
            @error="onVideoError"
          ></video>

          <div v-if="queueStore.activeFrameSrc && queueStore.hasVideoError" style="width:100%; height:100%; display:flex; align-items:center; justify-content:center; position:relative;">
            <img :src="queueStore.activeFrameSrc" style="width:100%; height:100%; object-fit:contain;" />
            <div style="position:absolute; bottom:12px; background:rgba(0,0,0,0.85); padding:6px 14px; border-radius:6px; display:flex; align-items:center; gap:10px; border:1px solid rgba(255,255,255,0.15);">
              <span style="font-size:11px; color:#cbd5e1;">{{ t('video_format_label') }}</span>
              <n-button size="tiny" type="primary" secondary @click="openInWindowsPlayer">{{ t('open_in_windows_player') }}</n-button>
            </div>
          </div>

          <div v-if="!queueStore.activeVideoSrc" class="stage-placeholder-grid">
            <div class="placeholder-hint">
              <span>{{ t('trim_choose_left') }}</span>
            </div>
          </div>
        </div>

        <!-- Marker Fast Actions Bar -->
        <WaveformTimeline
          v-if="queueStore.activeFilePath"
          style="margin-top:12px;"
          :file-path="queueStore.activeFilePath"
          :duration="maxTrimDuration"
          :current-time="currentTrimTime"
          :segments="[{ start: trimForm.start, end: trimForm.end, kind: 'keep' }]"
          @seek="seekPreviewTo"
        />

        <div v-if="queueStore.activeVideoSrc" style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:10px; margin-top:12px; background:var(--bg-sidebar); padding:8px 12px; border-radius:6px; border:1px solid var(--border-color);">
          <div style="font-size:12px; color:var(--text-muted); font-family:Consolas, monospace;">
            {{ t('current_frame') }} <b style="color:#34d399;">{{ currentTrimTimeFormatted }}</b>
          </div>
          <div style="display:flex; gap:10px; flex-wrap:wrap;">
            <n-button size="tiny" secondary type="primary" @click="setTrimStartFromCurrent">
              {{ t('btn_set_start') }}
            </n-button>
            <n-button size="tiny" secondary type="info" @click="setTrimEndFromCurrent">
              {{ t('btn_set_end') }}
            </n-button>
          </div>
        </div>
      </div>

      <div class="studio-panel">
        <div class="panel-header">
          <span>{{ t('trim_params_title') }}</span>
          <n-tag size="small" type="success" round>
            {{ formatTimecode(trimForm.start) }} — {{ formatTimecode(trimForm.end) }} ({{ trimEndTotal }} {{ t('sec_unit') }})
          </n-tag>
        </div>
        <div class="form-grid-2" style="margin-bottom:14px;">
          <div class="form-field">
            <label class="field-label">{{ t('time_start_label') }} {{ trimForm.start }} {{ t('sec_unit') }} ({{ formatTimecode(trimForm.start) }})</label>
            <n-slider v-model:value="trimForm.start" :min="0" :max="maxTrimDuration" :step="0.1" style="margin-bottom:8px;" />
            <div style="display:flex; gap:8px; align-items:center;">
              <n-input
                v-model:value="startTimecodeText"
                :placeholder="t('trim_timecode_placeholder')"
                style="flex:1; font-family:Consolas, monospace;"
                @blur="applyStartTimecode"
                @keyup.enter="applyStartTimecode"
              />
              <n-input-number v-model:value="trimForm.start" :min="0" :max="maxTrimDuration" :step="1" style="width:115px;" @update:value="onStartNumChange" />
            </div>
          </div>
          <div class="form-field">
            <label class="field-label">{{ t('time_end_label') }} {{ trimForm.end }} {{ t('sec_unit') }} ({{ formatTimecode(trimForm.end) }})</label>
            <n-slider v-model:value="trimForm.end" :min="0" :max="maxTrimDuration" :step="0.1" style="margin-bottom:8px;" />
            <div style="display:flex; gap:8px; align-items:center;">
              <n-input
                v-model:value="endTimecodeText"
                :placeholder="t('trim_timecode_placeholder')"
                style="flex:1; font-family:Consolas, monospace;"
                @blur="applyEndTimecode"
                @keyup.enter="applyEndTimecode"
              />
              <n-input-number v-model:value="trimForm.end" :min="0" :max="maxTrimDuration" :step="1" style="width:115px;" @update:value="onEndNumChange" />
            </div>
          </div>
        </div>

        <div class="form-field" style="display:flex; align-items:center; justify-content:space-between; background:var(--bg-sidebar); padding:10px 14px; border-radius:6px; border:1px solid var(--border-color); margin-bottom:16px;">
          <div style="padding-right:12px;">
            <div style="font-size:13px; font-weight:500;">{{ t('trim_accurate_title') }}</div>
            <div style="font-size:11px; color:var(--text-sub); margin-top:2px;">{{ t('trim_accurate_desc') }}</div>
          </div>
          <n-switch v-model:value="trimForm.accurate" size="small" />
        </div>

        <n-flex :size="10">
          <n-button type="primary" @click="runOp('trim')">{{ t('btn_trim_file') }}</n-button>
          <n-button secondary @click="runBatch('trim')">{{ t('btn_trim_queue') }}</n-button>
          <n-button quaternary @click="pushToPipeline('trim')">+ {{ t('btn_add_to_chain') }}</n-button>
        </n-flex>
      </div>
    </div>

    <!-- 1b. Multi-Trim & Cutout (Single Pass) -->
    <div v-if="subTrim === 'multi'" class="studio-panel">
      <div class="panel-header">
        <span>{{ t('multi_trim_title') }}</span>
        <n-tag size="small" type="success" round>{{ multiForm.segments.length }} {{ t('multi_trim_count') }}</n-tag>
      </div>

      <div class="studio-subtabs" style="margin-bottom:14px;">
        <button class="subtab-btn" :class="{ 'is-active': multiForm.mode === 'cut' }" @click="multiTouched = true; multiForm.mode = 'cut'">{{ t('multi_mode_cut') }}</button>
        <button class="subtab-btn" :class="{ 'is-active': multiForm.mode === 'keep' }" @click="multiTouched = true; multiForm.mode = 'keep'">{{ t('multi_mode_keep') }}</button>
      </div>

      <WaveformTimeline
        v-if="queueStore.activeFilePath"
        style="margin-bottom:14px;"
        :file-path="queueStore.activeFilePath"
        :duration="maxTrimDuration"
        :current-time="currentTrimTime"
        :segments="multiWaveformSegments"
        @seek="seekPreviewTo"
      />

      <div style="display:flex; flex-direction:column; gap:8px; margin-bottom:14px;">
        <div
          v-for="(seg, idx) in multiForm.segments"
          :key="idx"
          style="display:flex; align-items:center; gap:10px; flex-wrap:wrap;"
        >
          <span style="font-size:12px; color:var(--text-muted); min-width:26px;">#{{ idx + 1 }}</span>
          <n-input-number v-model:value="seg.start" :min="0" :step="0.5" size="small" style="width:120px;" />
          <span>→</span>
          <n-input-number v-model:value="seg.end" :min="0.1" :step="0.5" size="small" style="width:120px;" />
          <span style="font-size:12px; color:var(--text-muted);">{{ t('sec_unit') }}</span>
          <n-button
            v-if="multiForm.segments.length > 1"
            size="tiny"
            quaternary
            type="error"
            @click="removeMultiSegment(idx)"
          >
            {{ t('delete') }}
          </n-button>
        </div>
      </div>

      <n-flex :size="10">
        <n-button secondary @click="addMultiSegment">+ {{ t('btn_add_segment') }}</n-button>
        <n-button type="primary" @click="runOp('multi_trim')">{{ t('btn_apply_multi_trim') }}</n-button>
        <n-button quaternary @click="pushToPipeline('multi_trim')">+ {{ t('btn_add_to_chain') }}</n-button>
      </n-flex>
    </div>

    <!-- 1c. Reverse & Boomerang -->
    <div v-if="subTrim === 'reverse'" class="studio-panel">
      <div class="panel-header">
        <span>{{ t('reverse_title') }}</span>
      </div>
      <div class="studio-subtabs" style="margin-bottom:14px;">
        <button class="subtab-btn" :class="{ 'is-active': reverseForm.mode === 'reverse' }" @click="reverseTouched = true; reverseForm.mode = 'reverse'">{{ t('mode_reverse') }}</button>
        <button class="subtab-btn" :class="{ 'is-active': reverseForm.mode === 'boomerang' }" @click="reverseTouched = true; reverseForm.mode = 'boomerang'">{{ t('mode_boomerang') }}</button>
      </div>
      <div style="margin-bottom:16px; display:flex; align-items:center; gap:10px;">
        <n-switch v-model:value="reverseForm.mute" />
        <span style="font-size:13px;">{{ t('reverse_mute_label') }}</span>
      </div>
      <n-flex :size="10">
        <n-button type="primary" @click="runOp('reverse')">{{ t('btn_apply_reverse') }}</n-button>
        <n-button secondary @click="runBatch('reverse')">{{ t('btn_reverse_queue') }}</n-button>
        <n-button quaternary @click="pushToPipeline('reverse')">+ {{ t('btn_add_to_chain') }}</n-button>
      </n-flex>
    </div>

    <!-- 2. Split Form -->
    <div v-if="subTrim === 'split'" class="studio-panel">
      <div class="panel-header">
        <span>{{ t('split_title') }}</span>
      </div>
      <div class="form-field" style="max-width:480px; margin-bottom:16px;">
        <label class="field-label">{{ t('split_duration_label') }} {{ splitForm.chunk_duration }} {{ t('sec_unit') }}</label>
        <div style="display:flex; gap:10px; align-items:center;">
          <n-slider v-model:value="splitForm.chunk_duration" :min="5" :max="300" :step="5" style="flex:1;" />
          <n-input-number v-model:value="splitForm.chunk_duration" :min="1" :max="3600" style="width:100px;" />
        </div>
        <div style="display:flex; gap:6px; flex-wrap:wrap; margin-top:8px;">
          <n-button size="tiny" secondary @click="splitForm.chunk_duration = 15">{{ t('split_15s') }}</n-button>
          <n-button size="tiny" secondary @click="splitForm.chunk_duration = 30">{{ t('split_30s') }}</n-button>
          <n-button size="tiny" secondary @click="splitForm.chunk_duration = 60">{{ t('split_60s') }}</n-button>
          <n-button size="tiny" secondary @click="splitForm.chunk_duration = 180">{{ t('split_3m') }}</n-button>
        </div>
      </div>
      <n-button type="primary" @click="runOp('split')">{{ t('btn_split_file') }}</n-button>
    </div>

    <!-- 3. Speed Form -->
    <div v-if="subTrim === 'speed'" class="studio-panel">
      <div class="panel-header">
        <span>{{ t('speed_title') }}</span>
        <n-tag size="small" type="success" round>{{ t('speed_video_tag') }} {{ speedForm.speed }}x</n-tag>
      </div>

      <div style="display:flex; flex-direction:column; gap:16px; margin-bottom:18px;">
        <!-- Video Speed -->
        <div class="form-field">
          <label class="field-label">{{ t('speed_video_label') }}</label>
          <div style="display:flex; gap:12px; align-items:center;">
            <n-slider v-model:value="speedForm.speed" :min="0.25" :max="8" :step="0.25" style="flex:1;" />
            <n-input-number v-model:value="speedForm.speed" :min="0.25" :max="10" :step="0.25" style="width:110px;" />
          </div>
          <div style="display:flex; gap:6px; flex-wrap:wrap; margin-top:8px;">
            <n-button size="tiny" secondary @click="speedForm.speed = 0.5">0.5x</n-button>
            <n-button size="tiny" secondary @click="speedForm.speed = 0.75">0.75x</n-button>
            <n-button size="tiny" secondary @click="speedForm.speed = 1.25">1.25x</n-button>
            <n-button size="tiny" secondary @click="speedForm.speed = 1.5">1.5x</n-button>
            <n-button size="tiny" secondary @click="speedForm.speed = 2.0">2.0x</n-button>
            <n-button size="tiny" secondary @click="speedForm.speed = 4.0">4.0x</n-button>
          </div>
        </div>

        <!-- Audio Handling Mode (Separate Audio Speed) -->
        <div class="form-field">
          <label class="field-label">{{ t('audio_mode_label') }}</label>
          <n-radio-group v-model:value="speedForm.audio_mode" name="audio-mode-group">
            <n-space vertical>
              <n-radio value="sync">
                <b>{{ t('audio_mode_sync') }}</b>
                <span style="font-size:11px; color:var(--text-sub); display:block;">{{ t('audio_mode_sync_desc') }}</span>
              </n-radio>
              <n-radio value="keep_original">
                <b style="color:#34d399;">{{ t('audio_mode_original') }}</b>
                <span style="font-size:11px; color:var(--text-sub); display:block;">{{ t('audio_mode_original_desc') }}</span>
              </n-radio>
              <n-radio value="custom">
                <b>{{ t('audio_mode_custom') }}</b>
                <span style="font-size:11px; color:var(--text-sub); display:block;">{{ t('audio_mode_custom_desc') }}</span>
              </n-radio>
              <n-radio value="mute">
                <b>{{ t('audio_mode_mute') }}</b>
                <span style="font-size:11px; color:var(--text-sub); display:block;">{{ t('audio_mode_mute_desc') }}</span>
              </n-radio>
            </n-space>
          </n-radio-group>
        </div>

        <!-- Custom Audio Speed Slider -->
        <div v-if="speedForm.audio_mode === 'custom'" class="form-field" style="background:var(--bg-panel-subtle); padding:12px; border-radius:6px; border:1px solid var(--border-color);">
          <label class="field-label">{{ t('audio_speed_label') }}</label>
          <div style="display:flex; gap:12px; align-items:center;">
            <n-slider v-model:value="speedForm.audio_speed" :min="0.25" :max="8" :step="0.25" style="flex:1;" />
            <n-input-number v-model:value="speedForm.audio_speed" :min="0.25" :max="10" :step="0.25" style="width:110px;" />
          </div>
        </div>

        <!-- Keep Pitch Option -->
        <div v-if="speedForm.audio_mode !== 'mute'" class="form-field" style="display:flex; align-items:center; justify-content:space-between; background:var(--bg-sidebar); padding:10px 14px; border-radius:6px; border:1px solid var(--border-color);">
          <div>
            <div style="font-size:13px; font-weight:500;">{{ t('pitch_preserve_title') }}</div>
            <div style="font-size:11px; color:var(--text-sub);">{{ t('pitch_preserve_desc') }}</div>
          </div>
          <n-switch v-model:value="speedForm.keep_pitch" />
        </div>
      </div>

      <n-flex :size="10">
        <n-button type="primary" @click="runOp('change_speed')">{{ t('btn_speed_file') }}</n-button>
        <n-button secondary @click="runBatch('change_speed')">{{ t('btn_speed_queue') }}</n-button>
        <n-button quaternary @click="pushToPipeline('change_speed')">+ {{ t('btn_add_to_chain') }}</n-button>
      </n-flex>
    </div>

    <!-- 4. Merge Form -->
    <div v-if="subTrim === 'merge'" class="studio-panel">
      <div class="panel-header">
        <span>{{ t('merge_title') }}</span>
      </div>
      <div style="font-size:13px; color:var(--text-muted); margin-bottom:16px;">
        {{ t('merge_desc') }}
        {{ t('queue_contains') }} <b style="color:var(--accent);">{{ queueStore.fileQueue.length }}</b> {{ t('files_count_unit') }}
      </div>
      <n-button type="primary" @click="runMerge">{{ t('btn_merge_queue') }}</n-button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  NButton,
  NSlider,
  NInput,
  NInputNumber,
  NTag,
  NFlex,
  NRadioGroup,
  NRadio,
  NSpace,
  NSwitch,
  useMessage,
} from "naive-ui";
import { useQueueStore } from "@/stores/queue";
import { useConfigStore } from "@/stores/config";
import { usePipelineStore } from "@/stores/pipeline";
import { apiClient } from "@/api/client";
import WaveformTimeline from "@/components/WaveformTimeline.vue";

const { t } = useI18n();
const message = useMessage();
const queueStore = useQueueStore();
const configStore = useConfigStore();
const pipelineStore = usePipelineStore();

const subTrim = ref<"trim" | "multi" | "reverse" | "split" | "speed" | "merge">("trim");
const currentTrimTime = ref(0);

const multiForm = ref({
  mode: "cut" as "cut" | "keep",
  segments: [{ start: 5, end: 10 }],
});

const reverseForm = ref({
  mode: "reverse" as "reverse" | "boomerang",
  mute: false,
});

const multiWaveformSegments = computed(() =>
  multiForm.value.segments.map((s) => ({
    start: s.start,
    end: s.end,
    kind: multiForm.value.mode,
  })),
);

const addMultiSegment = () => {
  multiTouched.value = true;
  const last = multiForm.value.segments[multiForm.value.segments.length - 1];
  const nextStart = last ? Math.round((last.end + 2) * 10) / 10 : 0;
  multiForm.value.segments.push({ start: nextStart, end: nextStart + 5 });
};

const removeMultiSegment = (idx: number) => {
  multiTouched.value = true;
  multiForm.value.segments.splice(idx, 1);
};

const seekPreviewTo = (time: number) => {
  currentTrimTime.value = time;
  const video = document.getElementById("trim-preview-video") as HTMLVideoElement | null;
  if (video) {
    video.currentTime = time;
  }
};

const roundMs = (v: number) => Math.round(Math.max(0, Number(v) || 0) * 1000) / 1000;

const formatTimecode = (s: number) => {
  if (isNaN(s) || s < 0) return "00:00.000";
  const totalMs = Math.round(s * 1000);
  const ms = totalMs % 1000;
  const totalSec = Math.floor(totalMs / 1000);
  const sec = totalSec % 60;
  const totalMin = Math.floor(totalSec / 60);
  const min = totalMin % 60;
  const hrs = Math.floor(totalMin / 60);
  const base = `${min.toString().padStart(2, "0")}:${sec.toString().padStart(2, "0")}.${ms.toString().padStart(3, "0")}`;
  return hrs > 0 ? `${hrs.toString().padStart(2, "0")}:${base}` : base;
};

const parseTimecode = (raw: string): number | null => {
  const s = raw.trim().replace(",", ".");
  if (!s) return null;
  if (/^\d+(\.\d+)?$/.test(s)) {
    return roundMs(parseFloat(s));
  }
  const parts = s.split(":");
  if (parts.length === 2) {
    const m = Number(parts[0]);
    const sec = Number(parts[1]);
    if (!isNaN(m) && !isNaN(sec) && m >= 0 && sec >= 0) {
      return roundMs(m * 60 + sec);
    }
  } else if (parts.length === 3) {
    const h = Number(parts[0]);
    const m = Number(parts[1]);
    const sec = Number(parts[2]);
    if (!isNaN(h) && !isNaN(m) && !isNaN(sec) && h >= 0 && m >= 0 && sec >= 0) {
      return roundMs(h * 3600 + m * 60 + sec);
    }
  }
  return null;
};

const trimForm = ref({ start: 0, end: 60, accurate: false });
const startTimecodeText = ref("00:00.000");
const endTimecodeText = ref("01:00.000");
const splitForm = ref({ chunk_duration: 30 });
const speedForm = ref({
  speed: 1.0,
  audio_mode: "sync",
  audio_speed: 1.0,
  keep_pitch: true,
});

const suppressAuto = ref(false);
const multiTouched = ref(false);
const reverseTouched = ref(false);

const buildStepParams = (op: "trim" | "multi_trim" | "reverse" | "change_speed"): Record<string, unknown> => {
  if (op === "trim") {
    return {
      start: roundMs(trimForm.value.start),
      end: roundMs(trimForm.value.end),
      accurate: !!trimForm.value.accurate,
    };
  }
  if (op === "multi_trim") {
    return {
      mode: multiForm.value.mode,
      segments: multiForm.value.segments.map((s) => ({
        start: roundMs(s.start),
        end: roundMs(s.end),
      })),
      duration: queueStore.selectedMediaInfo?.duration || 0,
    };
  }
  if (op === "reverse") {
    return {
      mode: reverseForm.value.mode,
      mute: reverseForm.value.mute,
    };
  }
  return {
    speed: speedForm.value.speed,
    audio_mode: speedForm.value.audio_mode,
    audio_speed: speedForm.value.audio_speed,
    keep_pitch: speedForm.value.keep_pitch,
  };
};

const pushToPipeline = (op: "trim" | "multi_trim" | "reverse" | "change_speed") => {
  pipelineStore.addManualStep(op, buildStepParams(op));
  message.success(t("msg_added_to_chain"));
};

const maxTrimDuration = computed(() => {
  const dur = queueStore.selectedMediaInfo?.duration;
  return dur && dur > 0 ? roundMs(dur) : 120;
});

watch(
  () => trimForm.value.start,
  (val) => {
    const clean = roundMs(val);
    if (clean !== val) trimForm.value.start = clean;
    startTimecodeText.value = formatTimecode(clean);
  },
  { immediate: true }
);

watch(
  () => trimForm.value.end,
  (val) => {
    const clean = roundMs(val);
    if (clean !== val) trimForm.value.end = clean;
    endTimecodeText.value = formatTimecode(clean);
  },
  { immediate: true }
);

watch(
  () => [queueStore.activeFilePath, queueStore.selectedMediaInfo?.duration] as const,
  ([path, dur], [prevPath]) => {
    suppressAuto.value = true;
    if (path !== prevPath) {
      trimForm.value.start = 0;
    }
    if (dur && dur > 0) {
      trimForm.value.end = roundMs(dur);
    }
    queueMicrotask(() => {
      suppressAuto.value = false;
    });
  }
);

watch(
  () => [trimForm.value.start, trimForm.value.end, trimForm.value.accurate] as const,
  ([start, end]) => {
    if (suppressAuto.value || !queueStore.activeFilePath) return;
    const dur = queueStore.selectedMediaInfo?.duration || 0;
    const isDirty = end > start && (start > 0.01 || (dur > 0 && end < dur - 0.05));
    if (isDirty) {
      pipelineStore.upsertAutoStep("trim", buildStepParams("trim"));
    } else if (start <= 0.01 && (dur <= 0 || end >= dur - 0.05)) {
      pipelineStore.removeAutoStepIfReverted("trim");
    }
  }
);

watch(
  () => [speedForm.value.speed, speedForm.value.audio_mode, speedForm.value.audio_speed, speedForm.value.keep_pitch] as const,
  ([speed, audioMode]) => {
    if (suppressAuto.value) return;
    const isDirty = Math.abs(speed - 1.0) > 0.001 || audioMode !== "sync";
    if (isDirty) {
      pipelineStore.upsertAutoStep("change_speed", buildStepParams("change_speed"));
    } else {
      pipelineStore.removeAutoStepIfReverted("change_speed");
    }
  }
);

watch(
  multiForm,
  () => {
    if (suppressAuto.value || !multiTouched.value) return;
    const hasValid = multiForm.value.segments.some((s) => s.end > s.start);
    if (hasValid) {
      pipelineStore.upsertAutoStep("multi_trim", buildStepParams("multi_trim"));
    }
  },
  { deep: true }
);

watch(
  reverseForm,
  () => {
    if (suppressAuto.value || !reverseTouched.value) return;
    pipelineStore.upsertAutoStep("reverse", buildStepParams("reverse"));
  },
  { deep: true }
);

watch(
  () => pipelineStore.pendingNavTarget?.nonce,
  () => {
    const target = pipelineStore.consumePendingFor("trim");
    if (!target) return;
    suppressAuto.value = true;
    subTrim.value = target.subtab as typeof subTrim.value;
    const p = target.params;
    if (target.stepType === "trim") {
      if (typeof p.start === "number") trimForm.value.start = p.start;
      if (typeof p.end === "number") trimForm.value.end = p.end;
      if (typeof p.accurate === "boolean") trimForm.value.accurate = p.accurate;
    } else if (target.stepType === "change_speed") {
      if (typeof p.speed === "number") speedForm.value.speed = p.speed;
      if (typeof p.audio_mode === "string") speedForm.value.audio_mode = p.audio_mode;
      if (typeof p.audio_speed === "number") speedForm.value.audio_speed = p.audio_speed;
      if (typeof p.keep_pitch === "boolean") speedForm.value.keep_pitch = p.keep_pitch;
    } else if (target.stepType === "multi_trim") {
      multiTouched.value = true;
      if (p.mode === "cut" || p.mode === "keep") multiForm.value.mode = p.mode;
      if (Array.isArray(p.segments)) {
        multiForm.value.segments = p.segments.map((s) => ({
          start: Number((s as { start?: number }).start) || 0,
          end: Number((s as { end?: number }).end) || 0,
        }));
      }
    } else if (target.stepType === "reverse") {
      reverseTouched.value = true;
      if (p.mode === "reverse" || p.mode === "boomerang") reverseForm.value.mode = p.mode;
      if (typeof p.mute === "boolean") reverseForm.value.mute = p.mute;
    }
    queueMicrotask(() => {
      suppressAuto.value = false;
    });
  },
  { immediate: true }
);

const applyStartTimecode = () => {
  const parsed = parseTimecode(startTimecodeText.value);
  if (parsed !== null) {
    trimForm.value.start = Math.min(parsed, maxTrimDuration.value);
  }
  startTimecodeText.value = formatTimecode(trimForm.value.start);
};

const applyEndTimecode = () => {
  const parsed = parseTimecode(endTimecodeText.value);
  if (parsed !== null) {
    trimForm.value.end = Math.min(parsed, maxTrimDuration.value);
  }
  endTimecodeText.value = formatTimecode(trimForm.value.end);
};

const onStartNumChange = (v: number | null) => {
  if (v !== null) trimForm.value.start = roundMs(v);
};

const onEndNumChange = (v: number | null) => {
  if (v !== null) trimForm.value.end = roundMs(v);
};

const trimEndTotal = computed(() => {
  return roundMs(Math.max(0, trimForm.value.end - trimForm.value.start));
});

const currentTrimTimeFormatted = computed(() => formatTimecode(currentTrimTime.value));

const onTrimVideoTimeUpdate = (e: Event) => {
  const target = e.target as HTMLVideoElement | null;
  if (target) {
    currentTrimTime.value = target.currentTime;
  }
};

const setTrimStartFromCurrent = () => {
  trimForm.value.start = roundMs(currentTrimTime.value);
};

const setTrimEndFromCurrent = () => {
  trimForm.value.end = roundMs(currentTrimTime.value);
};

const onVideoError = () => {
  queueStore.hasVideoError = true;
};

const openInWindowsPlayer = () => {
  if (queueStore.activeFilePath) {
    apiClient.previewFile(queueStore.activeFilePath);
  }
};

const runOp = async (op: string) => {
  if (!queueStore.activeFilePath) {
    message.warning(t("msg_select_first"));
    return;
  }
  const params: Record<string, unknown> = {};
  if (configStore.config.output_dir) params.output_dir = configStore.config.output_dir;

  if (op === "trim") {
    params.start = roundMs(trimForm.value.start);
    params.end = roundMs(trimForm.value.end);
    params.accurate = !!trimForm.value.accurate;
  } else if (op === "multi_trim") {
    params.mode = multiForm.value.mode;
    params.segments = multiForm.value.segments.map((s) => ({
      start: roundMs(s.start),
      end: roundMs(s.end),
    }));
    params.duration = queueStore.selectedMediaInfo?.duration || 0;
  } else if (op === "reverse") {
    params.mode = reverseForm.value.mode;
    params.mute = reverseForm.value.mute;
  } else if (op === "split") {
    params.chunk_duration = splitForm.value.chunk_duration;
  } else if (op === "reverse") {
    params.mode = reverseForm.value.mode;
    params.mute = reverseForm.value.mute;
  } else if (op === "change_speed") {
    params.speed = speedForm.value.speed;
    params.audio_mode = speedForm.value.audio_mode;
    params.audio_speed = speedForm.value.audio_speed;
    params.keep_pitch = speedForm.value.keep_pitch;
  }

  await apiClient.startOperation(op, queueStore.activeFilePath, params);
};

const runBatch = async (op: string) => {
  if (queueStore.fileQueue.length === 0) {
    message.warning(t("msg_queue_empty_batch"));
    return;
  }
  const params: Record<string, unknown> = {};
  if (configStore.config.output_dir) params.output_dir = configStore.config.output_dir;

  if (op === "trim") {
    params.start = roundMs(trimForm.value.start);
    params.end = roundMs(trimForm.value.end);
    params.accurate = !!trimForm.value.accurate;
  } else if (op === "multi_trim") {
    params.mode = multiForm.value.mode;
    params.segments = multiForm.value.segments.map((s) => ({
      start: roundMs(s.start),
      end: roundMs(s.end),
    }));
    params.duration = queueStore.selectedMediaInfo?.duration || 0;
  } else if (op === "reverse") {
    params.mode = reverseForm.value.mode;
    params.mute = reverseForm.value.mute;
  } else if (op === "split") {
    params.chunk_duration = splitForm.value.chunk_duration;
  } else if (op === "reverse") {
    params.mode = reverseForm.value.mode;
    params.mute = reverseForm.value.mute;
  } else if (op === "change_speed") {
    params.speed = speedForm.value.speed;
    params.audio_mode = speedForm.value.audio_mode;
    params.audio_speed = speedForm.value.audio_speed;
    params.keep_pitch = speedForm.value.keep_pitch;
  }

  const paths = queueStore.fileQueue.map((f) => f.path);
  await apiClient.startBatch(op, paths, params);
};

const runMerge = async () => {
  if (queueStore.fileQueue.length < 2) {
    message.warning(t("msg_merge_min_files"));
    return;
  }
  const paths = queueStore.fileQueue.map((f) => f.path);
  const params: Record<string, unknown> = { files: paths };
  if (configStore.config.output_dir) params.output_dir = configStore.config.output_dir;

  await apiClient.startOperation("merge_videos", paths[0], params);
};
</script>
