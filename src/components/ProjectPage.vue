<script setup>
// Страница проекта как в Modrinth App (pages/project/Index.vue): шапка, вкладки
// «Описание / Версии / Галерея», установка конкретной версии. Инфо-панель — в BrowseSidebar.
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { marked } from 'marked';
import DOMPurify from 'dompurify';
import { api } from '../api.js';
import { browse, formatAgo, formatBytes, formatCategory, formatDate, formatLoader, formatNumber, friendlyError, sourceLabel, tagIcon, targetInstance } from '../browseState.js';
import { compatibleVersions, installVersion, isInstalled, isInstalling, notify } from '../browseActions.js';
import XdSelect from './XdSelect.vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

const loading = ref(true);
const error = ref('');
const project = ref(null);
const members = ref([]);
const tab = ref('description');
const compatible = ref([]);
const allVersions = ref(null);
const onlyCompatible = ref(true);
const versionsLoading = ref(false);
const versionsError = ref('');
const worlds = ref([]);
const world = ref('');
const worldOptions = computed(() => worlds.value.length
  ? worlds.value.map((w) => ({ value: w, label: stripMinecraftFormatting(w) }))
  : [{ value: '', label: 'нет миров', disabled: true }]);
const lightbox = ref(-1);
const bodyRef = ref(null);
const allVersionsKey = ref('');
const compatibleInstanceId = ref('');
const visibleVersionCount = ref(200);
let loadSeq = 0;
let versionsSeq = 0;
let allVersionsSeq = 0;
let worldsSeq = 0;

const projectType = computed(() => project.value?.project_type || browse.projectType);
const installed = computed(() => (browse.installedInstanceId === targetInstance.value?.id ? browse.installed[browse.openProjectId] || null : null));
const installing = computed(() => isInstalling(browse.openProjectId));
const preparing = ref(false);
const busy = computed(() => installing.value || preparing.value);
const best = computed(() => {
  const list = projectType.value === 'modpack' ? (allVersions.value || []) : compatible.value;
  return list.find((v) => v.versionType === 'release') || list[0] || null;
});
const canUpdate = computed(() => installed.value && best.value && installed.value.version_id !== best.value.id);
const gallery = computed(() => [...(Array.isArray(project.value?.gallery) ? project.value.gallery : [])].filter((item) => item && typeof item === 'object').sort((a, b) => ((Number(b.featured) || 0) - (Number(a.featured) || 0)) || ((Number(a.ordering) || 0) - (Number(b.ordering) || 0))));
const shownVersions = computed(() => {
  if (projectType.value === 'modpack') return allVersions.value || [];
  if (!onlyCompatible.value) return allVersions.value || [];
  return compatibleInstanceId.value === targetInstance.value?.id ? compatible.value : [];
});
const shownVersionsPage = computed(() => shownVersions.value.slice(0, visibleVersionCount.value));

marked.setOptions({ gfm: true, breaks: false });
function safeHttpUrl(value) {
  try {
    const url = new URL(String(value || ''));
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.href : '';
  } catch { return ''; }
}
function addHeadingIds(html) {
  try {
    const doc = new DOMParser().parseFromString(html, 'text/html');
    const used = new Set([...doc.querySelectorAll('[id]')].map((el) => el.id));
    for (const heading of doc.querySelectorAll('h1, h2, h3, h4, h5, h6')) {
      if (heading.id) continue;
      const base = heading.textContent.normalize('NFKD').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '') || 'section';
      let id = base;
      let suffix = 2;
      while (used.has(id)) { id = `${base}-${suffix}`; suffix += 1; }
      heading.id = id;
      used.add(id);
    }
    return doc.body.innerHTML;
  } catch { return html; }
}
const bodyHtml = computed(() => {
  const raw = stripMinecraftFormatting(project.value?.body || '');
  const html = marked.parse(raw);
  return addHeadingIds(DOMPurify.sanitize(html, { FORBID_TAGS: ['style', 'form', 'input', 'button', 'textarea', 'select'], ADD_ATTR: ['target'], ALLOWED_URI_REGEXP: /^(?:https?:|#)/i }));
});

function onBodyClick(e) {
  const a = e.target.closest?.('a[href]');
  if (!a) return;
  e.preventDefault();
  const href = a.getAttribute('href') || '';
  if (href.startsWith('#')) {
    let id = href.slice(1);
    try { id = decodeURIComponent(id); } catch { /* оставляем как есть */ }
    const target = [...(bodyRef.value?.querySelectorAll('[id], [name]') || [])].find((el) => el.id === id || el.getAttribute('name') === id);
    target?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    return;
  }
  const safe = safeHttpUrl(href);
  if (safe) api.openUrl(safe).catch((err) => notify('error', String(err)));
}

function normalizeVersions(list) {
  return (Array.isArray(list) ? list : []).filter((v) => v && typeof v === 'object').map((v) => ({
    ...v,
    loaders: Array.isArray(v.loaders) ? v.loaders : [],
    gameVersions: Array.isArray(v.gameVersions) ? v.gameVersions : [],
  }));
}
async function loadVersions(context = {}) {
  const projectId = context.projectId || browse.openProjectId;
  const source = context.source || browse.source;
  const pt = context.projectType || projectType.value;
  const instance = context.instance || targetInstance.value;
  const seq = ++versionsSeq;
  const contextCurrent = () => seq === versionsSeq && browse.openProjectId === projectId && browse.source === source && browse.projectType === pt && targetInstance.value?.id === instance?.id;
  versionsError.value = '';
  if (pt === 'modpack') { await loadAllVersions({ projectId, source, projectType: pt }); return; }
  versionsLoading.value = true;
  try {
    const list = await compatibleVersions(projectId, pt, instance, source);
    if (!contextCurrent()) return;
    compatible.value = normalizeVersions(list);
    compatibleInstanceId.value = instance?.id || '';
  } catch (e) {
    if (!contextCurrent()) return;
    compatible.value = [];
    compatibleInstanceId.value = '';
    versionsError.value = friendlyError(e);
  } finally {
    if (seq === versionsSeq) versionsLoading.value = false;
  }
}
async function loadAllVersions(context = {}) {
  const projectId = context.projectId || browse.openProjectId;
  const source = context.source || browse.source;
  const pt = context.projectType || projectType.value;
  const key = `${source}:${pt}:${projectId}`;
  if (allVersions.value && allVersionsKey.value === key) return;
  const seq = ++allVersionsSeq;
  const contextCurrent = () => seq === allVersionsSeq && browse.openProjectId === projectId && browse.source === source && browse.projectType === pt;
  versionsLoading.value = true;
  versionsError.value = '';
  try {
    const list = source === 'modrinth'
      ? await api.modrinthProjectVersions(projectId, [], [])
      : await api.sourceProjectVersions(source, pt, projectId, [], []);
    if (!contextCurrent()) return;
    allVersions.value = normalizeVersions(list);
    allVersionsKey.value = key;
  } catch (e) {
    if (!contextCurrent()) return;
    allVersions.value = [];
    allVersionsKey.value = '';
    versionsError.value = friendlyError(e);
  } finally {
    if (seq === allVersionsSeq) versionsLoading.value = false;
  }
}
function retryVersions() {
  allVersions.value = null;
  allVersionsKey.value = '';
  if (!onlyCompatible.value || projectType.value === 'modpack') loadAllVersions();
  else loadVersions();
}
async function loadWorlds(context = {}) {
  const pt = context.projectType || projectType.value;
  const instance = context.instance || targetInstance.value;
  const seq = ++worldsSeq;
  if (pt !== 'datapack' || !instance) { worlds.value = []; world.value = ''; return; }
  try {
    const c = await api.instanceContent(instance.id);
    if (seq !== worldsSeq || targetInstance.value?.id !== instance.id) return;
    worlds.value = (Array.isArray(c?.worlds) ? c.worlds : []).map((w) => w?.filename).filter((name) => typeof name === 'string' && name);
    if (!worlds.value.includes(world.value)) world.value = worlds.value[0] || '';
  } catch {
    if (seq === worldsSeq && targetInstance.value?.id === instance.id) { worlds.value = []; world.value = ''; }
  }
}

async function load() {
  const seq = ++loadSeq;
  const context = { projectId: browse.openProjectId, source: browse.source, projectType: browse.projectType, instance: targetInstance.value };
  loading.value = true;
  error.value = '';
  try {
    const r = context.source === 'modrinth'
      ? await api.modrinthProject(context.projectId)
      : await api.sourceProject(context.source, context.projectType, context.projectId);
    if (seq !== loadSeq || browse.openProjectId !== context.projectId || browse.source !== context.source) return;
    if (!r?.project || typeof r.project !== 'object') throw new Error('Источник вернул пустые данные проекта');
    project.value = { ...r.project, categories: Array.isArray(r.project.categories) ? r.project.categories : [], gallery: Array.isArray(r.project.gallery) ? r.project.gallery : [] };
    members.value = Array.isArray(r.members) ? r.members.filter((m) => m && typeof m === 'object') : [];
    browse.project = { ...project.value, members: members.value };
    const loadedContext = { ...context, projectType: project.value.project_type || context.projectType };
    await Promise.all([loadVersions(loadedContext), loadWorlds(loadedContext)]);
  } catch (e) {
    if (seq === loadSeq && browse.openProjectId === context.projectId && browse.source === context.source && browse.projectType === context.projectType) error.value = friendlyError(e);
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

watch(onlyCompatible, (v) => { visibleVersionCount.value = 200; if (!v) loadAllVersions(); });
watch(() => browse.openProjectId, () => { visibleVersionCount.value = 200; });
watch(() => targetInstance.value?.id, () => {
  versionsSeq += 1;
  worldsSeq += 1;
  compatible.value = [];
  compatibleInstanceId.value = '';
  versionsLoading.value = false;
  versionsError.value = '';
  visibleVersionCount.value = 200;
  worlds.value = [];
  world.value = '';
  if (project.value) { loadVersions(); loadWorlds(); }
});

async function install(version) {
  if (preparing.value || installing.value) return;
  const context = {
    projectId: browse.openProjectId,
    source: browse.source,
    projectType: projectType.value,
    instance: targetInstance.value,
    instanceId: targetInstance.value?.id || '',
    world: world.value,
    title: project.value?.title || '',
    icon: project.value?.icon_url || '',
  };
  preparing.value = true;
  try {
    let v = version || best.value;
    if (!v) {
      await loadVersions(context);
      if (browse.openProjectId !== context.projectId || browse.source !== context.source || targetInstance.value?.id !== context.instanceId) return;
      v = best.value;
    }
    if (!v) {
      notify('error', context.projectType === 'map' ? 'У карты нет доступных файлов для скачивания' : `Нет версии для ${context.instance?.loader || ''} ${context.instance?.mc_version || ''}`);
      return;
    }
    if (browse.openProjectId !== context.projectId || browse.source !== context.source || (context.projectType !== 'modpack' && targetInstance.value?.id !== context.instanceId)) return;
    await installVersion(context.projectId, context.projectType, v, context.title, context.world, context.icon, context);
    if (context.projectType === 'datapack') loadWorlds(context);
  } finally {
    preparing.value = false;
  }
}
function categoryLabel(c) {
  return ['fabric', 'forge', 'neoforge', 'quilt', 'iris', 'optifine', 'canvas', 'vanilla', 'datapack'].includes(String(c).toLowerCase())
    ? formatLoader(c)
    : formatCategory(c);
}
function openExternal() {
  const external = safeHttpUrl(project.value?.external_url);
  if (external) { api.openUrl(external).catch((e) => notify('error', String(e))); return; }
  if (browse.source !== 'modrinth') { notify('error', 'Источник вернул неподдерживаемую внешнюю ссылку.'); return; }
  const slug = encodeURIComponent(project.value?.slug || browse.openProjectId);
  const url = `https://modrinth.com/${encodeURIComponent(projectType.value)}/${slug}`;
  api.openUrl(url).catch((e) => notify('error', String(e)));
}
function back() { browse.openProjectId = ''; }
function typeBadge(t) { return t === 'release' ? 'R' : t === 'beta' ? 'B' : 'A'; }
function shortVersions(list) {
  if (!list?.length) return '';
  if (list.length <= 3) return list.join(', ');
  return `${list[list.length - 1]} – ${list[0]}`;
}
function onLightboxKey(e) {
  if (lightbox.value < 0) return;
  if (e.key === 'Escape') { e.stopPropagation(); lightbox.value = -1; }
  if (e.key === 'ArrowRight') lightbox.value = (lightbox.value + 1) % gallery.value.length;
  if (e.key === 'ArrowLeft') lightbox.value = (lightbox.value - 1 + gallery.value.length) % gallery.value.length;
}

onMounted(() => { load(); window.addEventListener('keydown', onLightboxKey, true); });
onUnmounted(() => { browse.project = null; window.removeEventListener('keydown', onLightboxKey, true); });
</script>

<template>
  <div class="project-page">
    <button class="project-back" type="button" @click="back">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 18l-6-6 6-6" /></svg>
      Назад к поиску
    </button>

    <div v-if="loading" class="project-skeleton"><div></div><div></div><div></div></div>
    <div v-else-if="error && !project" class="browse-empty"><strong>Не удалось открыть проект</strong><span>{{ error }}</span><button class="browse-btn" type="button" @click="load">Повторить</button></div>

    <template v-else-if="project">
      <header class="project-header">
        <span class="pc-icon project-icon"><img v-if="project.icon_url" :src="project.icon_url" alt="" /><span v-else>{{ stripMinecraftFormatting(project.title).charAt(0) }}</span></span>
        <div class="project-head-info">
          <h1>{{ stripMinecraftFormatting(project.title) }}</h1>
          <p>{{ stripMinecraftFormatting(project.description) }}</p>
          <div class="project-head-meta">
            <span class="pc-stat"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12M7 10l5 5 5-5M5 21h14" /></svg>{{ formatNumber(project.downloads) }}</span>
            <span class="pc-stat"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1.1L12 21l7.8-7.5 1-1.1a5.5 5.5 0 0 0 0-7.8z" /></svg>{{ formatNumber(project.followers) }}</span>
            <span class="pc-tag" v-for="c in project.categories" :key="c"><i v-if="tagIcon(c)" v-html="tagIcon(c)"></i>{{ categoryLabel(c) }}</span>
          </div>
        </div>
        <div class="project-head-actions">
          <XdSelect
            v-if="projectType === 'datapack'"
            class="project-world"
            prefix="Мир:"
            aria-label="Мир"
            :menu-min-width="220"
            :disabled="!worlds.length"
            v-model="world"
            :options="worldOptions"
          />
          <button
            class="pc-install project-install"
            type="button"
            :class="{ installed: installed && best && !canUpdate }"
            :disabled="busy || (installed && best && !canUpdate) || (projectType === 'datapack' && !world)"
            @click="install()"
          >
            <span v-if="busy" class="pc-spinner"></span>
            {{ busy ? (installing ? 'Установка…' : 'Подбираю версию…') : canUpdate ? 'Обновить' : installed && best ? 'Установлено' : installed ? 'Проверить версию' : projectType === 'modpack' ? 'Создать инстанс' : 'Установить' }}
          </button>
          <button class="browse-icon-btn" type="button" :title="`Открыть на ${sourceLabel(browse.source)}`" :aria-label="`Открыть на ${sourceLabel(browse.source)}`" @click="openExternal">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" /></svg>
          </button>
        </div>
      </header>
      <p class="project-compat-warn" v-if="projectType !== 'modpack' && !best && !loading">
        <span v-if="projectType === 'map'">У карты нет доступных файлов для скачивания.</span>
        <span v-else>Нет версии для {{ projectType === 'mod' ? targetInstance?.loader : '' }} {{ targetInstance?.mc_version }} — выбери другую во вкладке «Версии» или смени инстанс.</span>
      </p>

      <nav class="browse-tabs project-tabs">
        <button type="button" :class="{ active: tab === 'description' }" @click="tab = 'description'">Описание</button>
        <button type="button" :class="{ active: tab === 'versions' }" @click="tab = 'versions'">Версии</button>
        <button type="button" v-if="gallery.length" :class="{ active: tab === 'gallery' }" @click="tab = 'gallery'">Галерея <small>{{ gallery.length }}</small></button>
      </nav>

      <article v-if="tab === 'description'" ref="bodyRef" class="project-body markdown" v-html="bodyHtml" @click="onBodyClick"></article>

      <section v-else-if="tab === 'versions'" class="project-versions">
        <label class="project-toggle" v-if="projectType !== 'modpack'">
          <input type="checkbox" v-model="onlyCompatible" />
          <span v-if="projectType === 'map'">Все версии карты — мир встанет в saves инстанса «{{ stripMinecraftFormatting(targetInstance?.name) }}»</span>
          <span v-else>Только совместимые с «{{ stripMinecraftFormatting(targetInstance?.name) }}» ({{ projectType === 'mod' ? `${targetInstance?.loader} ` : '' }}{{ targetInstance?.mc_version }})</span>
        </label>
        <div v-if="versionsLoading" class="browse-empty"><span>Загружаю версии…</span></div>
        <div class="browse-warn" v-else-if="versionsError">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z" /><path d="M12 9v4M12 17h.01" /></svg>
          <span>{{ versionsError }}</span>
          <button class="browse-btn small" type="button" @click="retryVersions">Повторить</button>
        </div>
        <div v-else-if="!shownVersions.length" class="browse-empty"><strong>Версий нет</strong><span>Сними галочку совместимости, чтобы увидеть все.</span></div>
        <div v-else class="version-table">
          <div class="version-row version-row-head">
            <span></span><span>Название</span><span>Версии игры</span><span>Платформы</span><span>Опубликовано</span><span>Загрузки</span><span></span>
          </div>
          <div class="version-row" v-for="v in shownVersionsPage" :key="v.id" :class="{ current: installed?.version_id === v.id }">
            <span class="version-type" :class="v.versionType">{{ typeBadge(v.versionType) }}</span>
            <span class="version-name"><strong>{{ stripMinecraftFormatting(v.name || v.versionNumber) }}</strong><small>{{ stripMinecraftFormatting(v.versionNumber) }} · {{ formatBytes(v.files?.find((f) => f.primary)?.size || v.files?.[0]?.size) }}</small></span>
            <span class="version-tags">{{ shortVersions(v.gameVersions) }}</span>
            <span class="version-tags">{{ v.loaders.map(formatLoader).join(', ') }}</span>
            <span class="version-date" :title="formatDate(v.datePublished)">{{ formatAgo(v.datePublished) }}</span>
            <span class="version-dl">{{ formatNumber(v.downloads) }}</span>
            <span>
              <button class="browse-btn small" type="button" :disabled="busy || installed?.version_id === v.id || (projectType === 'datapack' && !world)" @click="install(v)">
                {{ installed?.version_id === v.id ? 'Стоит' : projectType === 'modpack' ? 'Создать' : 'Установить' }}
              </button>
            </span>
          </div>
        </div>
        <div class="actions-row" v-if="shownVersions.length > shownVersionsPage.length">
          <button class="browse-btn" type="button" @click="visibleVersionCount += 200">Показать ещё версии ({{ shownVersionsPage.length }} из {{ shownVersions.length }})</button>
        </div>
      </section>

      <section v-else class="project-gallery">
        <button v-for="(g, i) in gallery" :key="g.url" type="button" class="gallery-item" @click="lightbox = i">
          <img :src="g.url" :alt="stripMinecraftFormatting(g.title || '')" loading="lazy" />
          <span v-if="g.title">{{ stripMinecraftFormatting(g.title) }}</span>
        </button>
      </section>

      <Teleport to="body">
        <div v-if="lightbox >= 0 && gallery[lightbox]" class="gallery-lightbox" @click.self="lightbox = -1">
          <img :src="gallery[lightbox].raw_url || gallery[lightbox].url" :alt="gallery[lightbox].title || ''" />
          <div class="gallery-caption" v-if="gallery[lightbox].title || gallery[lightbox].description"><strong>{{ stripMinecraftFormatting(gallery[lightbox].title) }}</strong> {{ stripMinecraftFormatting(gallery[lightbox].description) }}</div>
          <button type="button" class="gallery-close" aria-label="Закрыть" @click="lightbox = -1"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
        </div>
      </Teleport>
    </template>
  </div>
</template>
