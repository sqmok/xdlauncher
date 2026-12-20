<script setup>
import { computed, ref, watch } from 'vue';
import { state } from '../api.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const props = defineProps({
  account: { type: Object, default: null },
});

const failed = ref(false);
const avatarUrl = computed(() => {
  const url = props.account?.type === 'xdaccount' ? props.account.avatar_url : '';
  return typeof url === 'string' && /^https:\/\/xdlaunch\.fun\/avatars\/[^?#]+$/.test(url) ? url : '';
});
const avatarSrc = computed(() => (avatarUrl.value ? `${avatarUrl.value}?v=${state.avatarCacheBust}` : ''));
const initial = computed(() => stripMinecraftFormatting(props.account?.username).slice(0, 1).toUpperCase() || '?');

watch(avatarSrc, () => { failed.value = false; });
</script>

<template>
  <span>
    <img v-if="avatarSrc && !failed" :src="avatarSrc" alt="" aria-hidden="true" draggable="false" @error="failed = true" />
    <template v-else>{{ initial }}</template>
  </span>
</template>
