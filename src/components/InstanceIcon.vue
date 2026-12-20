<script setup>
import { computed, ref, watch } from 'vue';
import { getInstanceIcon } from '../instanceIcons.js';

const props = defineProps({
  icon: { type: String, default: 'grass-block' },
  size: { type: Number, default: 42 },
});
const failed = ref(false);
const fallbackFailed = ref(false);
watch(() => props.icon, () => { failed.value = false; fallbackFailed.value = false; });
const isImage = computed(() => /^(data:image\/|https?:\/\/)/.test(props.icon || ''));
const item = computed(() => getInstanceIcon(props.icon));
const fallbackItem = computed(() => getInstanceIcon('grass-block'));
const src = computed(() => (failed.value ? fallbackItem.value.src : isImage.value ? props.icon : item.value.src));
function onError() {
  if (!failed.value) failed.value = true;
  else fallbackFailed.value = true;
}
const style = computed(() => ({
  width: `${props.size}px`,
  height: `${props.size}px`,
  borderRadius: `${Math.max(6, Math.round(props.size * 0.18))}px`,
  background: isImage.value && !failed.value ? 'transparent' : failed.value ? fallbackItem.value.background : item.value.background,
  overflow: 'hidden',
}));
</script>

<template>
  <span class="custom-emoji" :style="style">
    <img v-if="!fallbackFailed" :src="src" alt="" draggable="false" style="display:block;width:100%;height:100%;object-fit:cover;user-select:none" @error="onError" />
  </span>
</template>
