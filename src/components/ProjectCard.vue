<script setup>
// Порт packages/ui/src/components/project/card/ProjectCard.vue (grid / list).
import { computed, ref, watch } from 'vue';
import { browse, formatAgo, formatCategory, formatLoader, formatNumber, projectColor, tagIcon } from '../browseState.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const props = defineProps({
  hit: { type: Object, required: true },
  layout: { type: String, default: 'list' },
  installed: { type: Boolean, default: false },
  installing: { type: Boolean, default: false },
  installLabel: { type: String, default: 'Установить' },
});
const emit = defineEmits(['open', 'install']);

const LOADERS = new Set(['fabric', 'forge', 'neoforge', 'quilt', 'liteloader', 'modloader', 'rift', 'babric', 'legacy-fabric', 'ornithe', 'nilloader', 'iris', 'optifine', 'canvas', 'vanilla', 'minecraft', 'datapack', 'bukkit', 'paper', 'spigot', 'folia', 'purpur', 'sponge', 'velocity', 'waterfall', 'bungeecord', 'java-agent', 'bta-babric']);

const cssColor = computed(() => projectColor(props.hit.color) || '#1b1d22');
const banner = computed(() => props.hit.featured_gallery || (Array.isArray(props.hit.gallery) ? props.hit.gallery[0] : '') || '');
const tags = computed(() => {
  const display = Array.isArray(props.hit.display_categories) ? props.hit.display_categories : [];
  const categories = Array.isArray(props.hit.categories) ? props.hit.categories : [];
  const cats = (display.length ? display : categories).filter((tag) => typeof tag === 'string' && tag);
  const visible = cats.filter((c) => !LOADERS.has(c) || browse.projectType === 'shader' || browse.projectType === 'modpack');
  const max = props.layout === 'grid' ? 6 : 4;
  return { shown: visible.slice(0, max), extra: Math.max(0, visible.length - max) };
});
const environment = computed(() => {
  const env = Array.isArray(props.hit.environment) && typeof props.hit.environment[0] === 'string' ? props.hit.environment[0] : '';
  if (!env || browse.projectType !== 'mod') return '';
  if (env.startsWith('client_only')) return 'Клиент';
  if (env.startsWith('server_only') || env === 'dedicated_server_only') return 'Сервер';
  if (env === 'client_and_server' || env.startsWith('client_or_server')) return 'Клиент и сервер';
  return '';
});
const author = computed(() => stripMinecraftFormatting(props.hit.organization || props.hit.author || ''));
const iconFailed = ref(false);
const bannerFailed = ref(false);
const updated = computed(() => formatAgo(props.hit.date_modified));
const downloadsLabel = computed(() => (browse.source === 'minecraft-inside' || browse.source === 'ruminecraft' ? 'Просмотры' : 'Загрузки'));
const followsLabel = computed(() => (browse.source === 'minecraft-inside' ? 'Комментарии' : 'Подписчики'));
const label = (tag) => (LOADERS.has(tag) ? formatLoader(tag) : formatCategory(tag));
const initial = computed(() => stripMinecraftFormatting(props.hit.name || '?').trim().charAt(0).toUpperCase() || '?');
const summary = computed(() => stripMinecraftFormatting(props.hit.summary || props.hit.description || ''));
watch(() => props.hit.icon_url, () => { iconFailed.value = false; });
watch(banner, () => { bannerFailed.value = false; });

function open() { emit('open', props.hit); }
</script>

<template>
  <article
    class="pc"
    :class="[`pc-${layout}`]"
    tabindex="0"
    role="link"
    :aria-label="`Открыть проект ${stripMinecraftFormatting(hit.name)}`"
    @click="open"
    @keydown.enter.self.prevent="open"
    @keydown.space.self.prevent="open"
  >
    <template v-if="layout === 'grid'">
      <div class="pc-banner" :style="{ '--pc-color': cssColor }">
        <img v-if="banner && !bannerFailed" :src="banner" alt="" loading="lazy" @error="bannerFailed = true" />
      </div>
      <div class="pc-body">
        <div class="pc-head">
          <span class="pc-icon"><img v-if="hit.icon_url && !iconFailed" :src="hit.icon_url" alt="" loading="lazy" @error="iconFailed = true" /><span v-else>{{ initial }}</span></span>
          <div class="pc-info">
            <div class="pc-title-row">
              <h3 class="pc-title">{{ stripMinecraftFormatting(hit.name) }}</h3>
              <span class="pc-author" v-if="author">от {{ author }}</span>
            </div>
            <p class="pc-summary">{{ summary }}</p>
          </div>
        </div>
        <div class="pc-actions" @click.stop>
          <button class="pc-install" type="button" :class="{ installed }" :disabled="installed || installing" :aria-label="`${installed ? 'Установлено' : installLabel}: ${stripMinecraftFormatting(hit.name)}`" @click="emit('install', hit)">
            <svg v-if="installed" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
            <span v-else-if="installing" class="pc-spinner"></span>
            <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>
            {{ installed ? 'Установлено' : installing ? 'Установка…' : installLabel }}
          </button>
        </div>
        <div class="pc-foot">
          <div class="pc-tags">
            <span class="pc-tag pc-env" v-if="environment">{{ environment }}</span>
            <span class="pc-tag" v-for="t in tags.shown" :key="t"><i v-if="tagIcon(t)" v-html="tagIcon(t)"></i>{{ label(t) }}</span>
            <span class="pc-tag" v-if="tags.extra">+{{ tags.extra }}</span>
          </div>
          <div class="pc-stats-row">
            <span class="pc-stat" :title="downloadsLabel"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>{{ formatNumber(hit.downloads) }}</span>
            <span class="pc-stat" :title="followsLabel"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1.1L12 21l7.8-7.5 1-1.1a5.5 5.5 0 0 0 0-7.8z" /></svg>{{ formatNumber(hit.follows) }}</span>
            <span class="pc-date" v-if="updated">обновлён {{ updated }}</span>
          </div>
        </div>
      </div>
    </template>

    <div v-else class="pc-list">
      <span class="pc-icon pc-list-icon"><img v-if="hit.icon_url && !iconFailed" :src="hit.icon_url" alt="" loading="lazy" @error="iconFailed = true" /><span v-else>{{ initial }}</span></span>
      <div class="pc-list-info">
        <div class="pc-title-row">
          <h3 class="pc-title">{{ stripMinecraftFormatting(hit.name) }}</h3>
          <span class="pc-author" v-if="author">от {{ author }}</span>
        </div>
        <p class="pc-summary">{{ summary }}</p>
      </div>
      <div class="pc-list-actions" @click.stop>
        <button class="pc-install" type="button" :class="{ installed }" :disabled="installed || installing" :aria-label="`${installed ? 'Установлено' : installLabel}: ${stripMinecraftFormatting(hit.name)}`" @click="emit('install', hit)">
          <svg v-if="installed" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
          <span v-else-if="installing" class="pc-spinner"></span>
          <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>
          {{ installed ? 'Установлено' : installing ? 'Установка…' : installLabel }}
        </button>
      </div>
      <div class="pc-list-stats">
        <div class="pc-stats-row">
          <span class="pc-stat" :title="downloadsLabel"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>{{ formatNumber(hit.downloads) }}</span>
          <span class="pc-stat" :title="followsLabel"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1.1L12 21l7.8-7.5 1-1.1a5.5 5.5 0 0 0 0-7.8z" /></svg>{{ formatNumber(hit.follows) }}</span>
        </div>
        <span class="pc-date" v-if="updated">обновлён {{ updated }}</span>
      </div>
      <div class="pc-list-tags pc-tags">
        <span class="pc-tag pc-env" v-if="environment">{{ environment }}</span>
        <span class="pc-tag" v-for="t in tags.shown" :key="t"><i v-if="tagIcon(t)" v-html="tagIcon(t)"></i>{{ label(t) }}</span>
        <span class="pc-tag" v-if="tags.extra">+{{ tags.extra }}</span>
      </div>
    </div>
  </article>
</template>
