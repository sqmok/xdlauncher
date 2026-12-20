<script setup>
// Порт сценария creation-flow-modal из Modrinth App (code-main):
// SetupTypeStage (поиск проекта / custom setup / загрузка .mrpack / импорт)
// и CustomSetupStage (имя и иконка, версия игры, загрузчик и его версия).
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { api, beginOperation, canStartOperation, endOperation, state } from '../api.js';
import { instanceIcons } from '../instanceIcons.js';
import InstanceIcon from './InstanceIcon.vue';
import InstanceIconPicker from './InstanceIconPicker.vue';
import XdCombobox from './XdCombobox.vue';
import XdSelect from './XdSelect.vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

const props = defineProps({
  versions: { type: Array, default: () => [] },
  initialGroup: { type: String, default: '' },
});
const emit = defineEmits(['close', 'created']);

const LOADERS = [
  { value: 'vanilla', label: 'Vanilla' },
  { value: 'fabric', label: 'Fabric' },
  { value: 'forge', label: 'Forge' },
  { value: 'neoforge', label: 'NeoForge' },
  { value: 'optifine', label: 'OptiFine' },
];
const MOD_LOADERS = ['fabric', 'forge', 'neoforge'];
// Файлы пока передаются backend одним base64-аргументом, поэтому без потокового
// контракта держим безопасный лимит вместо чтения любого файла целиком в память.
const MAX_BASE64_FILE_BYTES = 64 * 1024 * 1024;

const stage = ref('setup'); // setup | custom
const busy = ref('');
const error = ref('');
const partialInstance = ref(null);
const modalRef = ref(null);
const searchInputRef = ref(null);
let previouslyFocused = null;

function startOperation(kind) {
  if (!canStartOperation(kind)) {
    error.value = 'Дождись окончания текущей операции, затем попробуй ещё раз.';
    return false;
  }
  beginOperation(kind);
  return true;
}

// --- поиск известного проекта (SetupTypeStage) ---
const searchQuery = ref('');
const searchResults = ref([]);
const searchOpen = ref(false);
const searchLoading = ref(false);
let searchTimer = null;
let searchSeq = 0;

function hitType(hit) {
  return hit._xdType || hit.project_type || hit.projectType || 'mod';
}

async function runProjectSearch(query) {
  const seq = ++searchSeq;
  const q = query.trim();
  if (!q) {
    searchResults.value = [];
    searchLoading.value = false;
    return;
  }
  searchLoading.value = true;
  try {
    const [mods, packs] = await Promise.allSettled([
      api.modrinthBrowse(q, 'project_types = `mod`', 'relevance', 0, 6),
      api.modrinthBrowse(q, 'project_types = `modpack`', 'relevance', 0, 6),
    ]);
    if (seq !== searchSeq) return;
    const tag = (r, type) => (r.status === 'fulfilled' ? (r.value?.hits || []).map((h) => ({ ...h, name: stripMinecraftFormatting(h.name), description: stripMinecraftFormatting(h.summary || h.description), _xdType: type })) : []);
    const merged = [...tag(packs, 'modpack'), ...tag(mods, 'mod')];
    merged.sort((a, b) => (b.downloads || 0) - (a.downloads || 0));
    searchResults.value = merged.slice(0, 8);
    if (mods.status === 'rejected' && packs.status === 'rejected') {
      error.value = `Не удалось выполнить поиск: ${stripMinecraftFormatting(String(mods.reason))}`;
    } else if (!partialInstance.value) {
      error.value = '';
    }
  } finally {
    if (seq === searchSeq) searchLoading.value = false;
  }
}

watch(searchQuery, (q) => {
  clearTimeout(searchTimer);
  if (!partialInstance.value) error.value = '';
  searchOpen.value = !!q.trim();
  searchTimer = setTimeout(() => runProjectSearch(q), 300);
});

function pickVersion(list) {
  return list.find((v) => v.versionType === 'release') || list[0] || null;
}

async function selectProject(hit) {
  if (busy.value || partialInstance.value) return;
  const type = hitType(hit);
  const kind = type === 'modpack' ? 'install' : 'create';
  if (!startOperation(kind)) return;
  error.value = '';
  searchOpen.value = false;
  busy.value = type === 'modpack' ? `Устанавливаю модпак «${hit.name}»…` : `Готовлю инстанс для «${hit.name}»…`;
  let created = null;
  try {
    const versions = await api.modrinthProjectVersions(hit.project_id, [], []);
    if (type === 'modpack') {
      const version = pickVersion(versions);
      if (!version) throw new Error('у модпака нет доступных версий');
      const instance = await api.modrinthInstallModpack(version.id, hit.icon_url || 'chest');
      created = [instance, `Модпак «${hit.name}» установлен как инстанс «${stripMinecraftFormatting(instance.name)}».`];
    } else {
      const supported = versions.filter((v) => (v.loaders || []).some((l) => MOD_LOADERS.includes(l)));
      if (!supported.length) throw new Error('у проекта нет версий для поддерживаемых загрузчиков (Fabric, Forge или NeoForge)');
      const version = pickVersion(supported);
      selectedProject.value = { hit, version, versions: supported };
      loader.value = MOD_LOADERS.find((l) => (version.loaders || []).includes(l)) || 'fabric';
      const gameVersions = version.gameVersions || [];
      mcVersion.value = props.versions.find((v) => gameVersions.includes(v)) || gameVersions[0] || mcVersion.value;
      icon.value = hit.icon_url || icon.value;
      nameTouched.value = false;
      stage.value = 'custom';
    }
  } catch (e) {
    error.value = `${hit.name}: ${stripMinecraftFormatting(String(e))}`;
  } finally {
    busy.value = '';
    endOperation(kind);
  }
  if (created) emit('created', created[0], created[1]);
}

// --- пользовательская настройка (CustomSetupStage) ---
const selectedProject = ref(null);
const name = ref('');
const nameTouched = ref(false);
const group = ref(props.initialGroup || '');
const icon = ref('grass-block');
const iconPickerOpen = ref(false);
const mcVersion = ref(state.config?.last_version || props.versions[0] || '');
const loader = ref(state.config?.last_loader || 'vanilla');
const loaderVersion = ref('');
const loaderVersions = ref([]);
const loaderVersionsLoading = ref(false);
const loaderVersionError = ref('');
const stableOnly = ref(true);
const loaderCache = new Map();
let loaderSeq = 0;
let loaderTimer = null;
watch(() => props.versions, (versions) => {
  if (!mcVersion.value && versions.length) mcVersion.value = versions[0];
});

const loaderLabel = (value) => LOADERS.find((l) => l.value === value)?.label || value;
const autoName = computed(() => {
  if (selectedProject.value) return selectedProject.value.hit.name;
  if (!mcVersion.value) return '';
  const base = `${loaderLabel(loader.value)} ${mcVersion.value}`;
  const names = new Set(state.instances.map((i) => i.name));
  if (!names.has(base)) return base;
  let n = 1;
  while (names.has(`${base} (${n})`)) n += 1;
  return `${base} (${n})`;
});
watch(autoName, (value) => { if (!nameTouched.value) name.value = value; }, { immediate: true });

const gameVersionOptions = computed(() => {
  if (!selectedProject.value) return props.versions;
  const all = selectedProject.value.versions.flatMap((v) => v.gameVersions || []);
  const ordered = props.versions.filter((v) => all.includes(v));
  return [...new Set([...ordered, ...all])];
});
const allowedLoaders = computed(() => {
  if (!selectedProject.value) return null;
  const forGame = selectedProject.value.versions.filter((v) => (v.gameVersions || []).includes(mcVersion.value));
  return new Set(forGame.flatMap((v) => v.loaders || []).filter((l) => MOD_LOADERS.includes(l)));
});
watch(allowedLoaders, (allowed) => {
  if (allowed && allowed.size && !allowed.has(loader.value)) loader.value = [...allowed][0];
});
const projectVersionForSelection = computed(() => {
  if (!selectedProject.value) return null;
  const compatible = selectedProject.value.versions.filter((v) =>
    (v.gameVersions || []).includes(mcVersion.value) && (v.loaders || []).includes(loader.value));
  return pickVersion(compatible);
});
const hasStableSplit = computed(() => loaderVersions.value.some((v) => v.stable) && loaderVersions.value.some((v) => !v.stable));
const loaderVersionOptions = computed(() => {
  const list = stableOnly.value && hasStableSplit.value
    ? loaderVersions.value.filter((v) => v.stable)
    : loaderVersions.value;
  return list.map((v) => ({ value: v.version, label: v.stable ? `${v.version} · стабильная` : v.version }));
});
const canCreate = computed(() => !busy.value && !partialInstance.value && !!mcVersion.value.trim() && !!name.value.trim()
  && !loaderVersionsLoading.value
  && (loader.value === 'vanilla' || !!loaderVersion.value)
  && (!selectedProject.value || !!projectVersionForSelection.value));

async function fetchLoaderVersions() {
  const seq = ++loaderSeq;
  loaderVersionError.value = '';
  loaderVersionsLoading.value = false;
  if (loader.value === 'vanilla' || !mcVersion.value.trim()) {
    loaderVersions.value = [];
    loaderVersion.value = '';
    return;
  }
  const key = `${loader.value}:${mcVersion.value.trim()}`;
  if (loaderCache.has(key)) {
    loaderVersions.value = loaderCache.get(key);
  } else {
    loaderVersionsLoading.value = true;
    try {
      const list = await api.getLoaderVersions(loader.value, mcVersion.value.trim());
      loaderCache.set(key, list || []);
      if (seq !== loaderSeq) return;
      loaderVersions.value = list || [];
    } catch (e) {
      if (seq !== loaderSeq) return;
      loaderVersions.value = [];
      loaderVersionError.value = stripMinecraftFormatting(String(e));
    } finally {
      if (seq === loaderSeq) loaderVersionsLoading.value = false;
    }
  }
  const preferred = loaderVersions.value.find((v) => v.stable) || loaderVersions.value[0];
  loaderVersion.value = preferred?.version || '';
}
function scheduleLoaderVersions() {
  clearTimeout(loaderTimer);
  loaderSeq += 1;
  loaderVersionError.value = '';
  if (loader.value === 'vanilla' || !mcVersion.value.trim()) {
    loaderVersions.value = [];
    loaderVersion.value = '';
    loaderVersionsLoading.value = false;
    return;
  }
  loaderVersionsLoading.value = true;
  loaderTimer = setTimeout(fetchLoaderVersions, 250);
}
watch([loader, mcVersion], scheduleLoaderVersions, { immediate: true });
watch(stableOnly, () => {
  if (loaderVersionOptions.value.length && !loaderVersionOptions.value.some((o) => o.value === loaderVersion.value)) {
    loaderVersion.value = loaderVersionOptions.value[0].value;
  }
});

function clearProject() {
  selectedProject.value = null;
  nameTouched.value = false;
}

async function createCustom() {
  if (!canCreate.value || !startOperation('create')) return;
  error.value = '';
  busy.value = 'Создаю инстанс…';
  let created = null;
  try {
    const instance = await api.createInstance({
      name: name.value.trim(),
      mc_version: mcVersion.value.trim(),
      loader: loader.value,
      loader_version: loader.value === 'vanilla' ? '' : loaderVersion.value,
      group: group.value.trim(),
      icon: icon.value,
      notes: selectedProject.value ? `Modrinth: ${selectedProject.value.hit.name}` : '',
    });
    if (selectedProject.value) {
      busy.value = `Устанавливаю «${selectedProject.value.hit.name}»…`;
      try {
        await api.modrinthInstallVersion(projectVersionForSelection.value.id, instance.id, null);
      } catch (e) {
        partialInstance.value = instance;
        error.value = `Инстанс «${stripMinecraftFormatting(instance.name)}» создан, но проект не установился: ${stripMinecraftFormatting(String(e))}`;
      }
      if (!partialInstance.value) created = [instance, `Инстанс «${stripMinecraftFormatting(instance.name)}» создан, «${selectedProject.value.hit.name}» установлен.`];
    } else {
      created = [instance, `Инстанс «${stripMinecraftFormatting(instance.name)}» создан.`];
    }
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
  } finally {
    busy.value = '';
    endOperation('create');
  }
  if (created) emit('created', created[0], created[1]);
}

// --- иконка: загрузка, случайная, из набора ---
const iconInput = ref(null);
function onIconFile(event) {
  const file = event.target.files?.[0];
  event.target.value = '';
  if (!file) return;
  if (file.size > 2 * 1024 * 1024) {
    error.value = 'Иконка слишком большая: максимум 2 МБ.';
    return;
  }
  if (file.type && !file.type.startsWith('image/')) {
    error.value = 'Иконкой может быть только файл изображения.';
    return;
  }
  const reader = new FileReader();
  reader.onload = () => { icon.value = String(reader.result || 'grass-block'); };
  reader.onerror = () => { error.value = 'Не удалось прочитать файл иконки.'; };
  reader.readAsDataURL(file);
}
function randomIcon() {
  const pool = instanceIcons.filter((i) => i.id !== icon.value);
  icon.value = pool[Math.floor(Math.random() * pool.length)]?.id || 'grass-block';
}
const iconIsImage = computed(() => icon.value.startsWith('data:image/') || /^https?:\/\//.test(icon.value));

// --- загрузка .mrpack и импорт инстанса ---
const packInput = ref(null);
const importInput = ref(null);

function validateBase64File(file) {
  if (file.size <= MAX_BASE64_FILE_BYTES) return true;
  error.value = `Файл «${stripMinecraftFormatting(file.name)}» больше 64 МБ. Пока backend принимает файлы только целиком в base64, такие файлы безопасно передать нельзя.`;
  return false;
}
async function fileToBase64(file) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const parts = [];
  for (let i = 0; i < bytes.length; i += 0x8000) {
    parts.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)));
    if (i > 0 && i % (4 * 1024 * 1024) === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  return btoa(parts.join(''));
}

async function onPackFile(event) {
  const file = event.target.files?.[0];
  event.target.value = '';
  if (!file || busy.value || partialInstance.value || !validateBase64File(file) || !startOperation('install')) return;
  error.value = '';
  busy.value = `Устанавливаю модпак из файла «${stripMinecraftFormatting(file.name)}»…`;
  let created = null;
  try {
    const instance = await api.modrinthInstallModpackFile(file.name, await fileToBase64(file), 'chest');
    created = [instance, `Модпак из файла установлен как инстанс «${stripMinecraftFormatting(instance.name)}».`];
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
  } finally {
    busy.value = '';
    endOperation('install');
  }
  if (created) emit('created', created[0], created[1]);
}

async function onImportFile(event) {
  const file = event.target.files?.[0];
  event.target.value = '';
  if (!file || busy.value || partialInstance.value || !validateBase64File(file) || !startOperation('create')) return;
  error.value = '';
  busy.value = `Импортирую инстанс из «${stripMinecraftFormatting(file.name)}»…`;
  let created = null;
  try {
    const instance = await api.importInstanceFile(file.name, await fileToBase64(file));
    created = [instance, `Инстанс «${stripMinecraftFormatting(instance.name)}» импортирован.`];
  } catch (e) {
    error.value = stripMinecraftFormatting(String(e));
  } finally {
    busy.value = '';
    endOperation('create');
  }
  if (created) emit('created', created[0], created[1]);
}

function finishPartial(launch = true) {
  if (partialInstance.value) emit('created', partialInstance.value, `Инстанс «${stripMinecraftFormatting(partialInstance.value.name)}» создан.`, { launch });
}
function close() {
  if (busy.value) return;
  if (partialInstance.value) finishPartial(false);
  else emit('close');
}
function onSearchFocusOut(event) {
  if (!event.currentTarget.contains(event.relatedTarget)) searchOpen.value = false;
}
function onModalKeydown(event) {
  if (event.key === 'Escape') {
    event.preventDefault();
    if (searchOpen.value) searchOpen.value = false;
    else close();
    return;
  }
  if (event.key !== 'Tab' || !modalRef.value) return;
  const focusable = [...modalRef.value.querySelectorAll('button:not(:disabled), input:not(:disabled), [href], [tabindex]:not([tabindex="-1"])')]
    .filter((el) => el.offsetParent !== null);
  if (!focusable.length) return;
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}
onMounted(() => {
  previouslyFocused = document.activeElement;
  window.addEventListener('keydown', onModalKeydown);
  nextTick(() => searchInputRef.value?.focus());
});
onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  clearTimeout(loaderTimer);
  window.removeEventListener('keydown', onModalKeydown);
  if (previouslyFocused?.isConnected) previouslyFocused.focus?.();
});
</script>

<template>
  <div class="create-backdrop" @click.self="close">
    <div ref="modalRef" class="create-modal" role="dialog" aria-modal="true" aria-label="Создать инстанс" tabindex="-1">
      <div class="create-head">
        <h2>{{ stage === 'custom' ? 'Настройка инстанса' : 'Создать инстанс' }}</h2>
        <button class="create-close" type="button" aria-label="Закрыть" :disabled="!!busy" @click="close">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
        </button>
      </div>

      <p class="error-text create-error" v-if="error">{{ error }}</p>

      <!-- Этап 1: выбор способа создания -->
      <div class="create-body" v-if="stage === 'setup'">
        <span class="create-label">Знаешь, во что хочешь играть?</span>
        <p class="create-hint" v-if="group">Группа «{{ group }}» применится при пользовательской настройке инстанса.</p>
        <div class="create-search" @focusout="onSearchFocusOut">
          <svg class="create-search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
          <input
            ref="searchInputRef"
            type="text"
            v-model="searchQuery"
            placeholder="Поиск мода или модпака…"
            aria-label="Поиск мода или модпака"
            role="combobox"
            aria-autocomplete="list"
            aria-controls="create-project-search-results"
            :aria-expanded="searchOpen && !!searchQuery.trim()"
            :disabled="!!busy"
            @focus="searchOpen = !!searchQuery.trim()"
            @keydown.enter.prevent="searchResults[0] && selectProject(searchResults[0])"
          />
          <div id="create-project-search-results" class="create-search-menu" role="listbox" aria-label="Результаты поиска" v-if="searchOpen && searchQuery.trim()">
            <div class="create-search-empty" v-if="searchLoading">Загрузка…</div>
            <div class="create-search-empty" v-else-if="!searchResults.length">Ничего не найдено</div>
            <button
              v-for="hit in searchResults"
              :key="hit.project_id"
              type="button"
              class="create-search-item"
              role="option"
              aria-selected="false"
              @mousedown.prevent="selectProject(hit)"
              @click="selectProject(hit)"
            >
              <img v-if="hit.icon_url" class="create-search-img" :src="hit.icon_url" alt="" loading="lazy" />
              <span v-else class="create-search-img create-search-letter">{{ (hit.name || '?').charAt(0).toUpperCase() }}</span>
              <span class="create-search-main">
                <span class="create-search-name">{{ hit.name }}</span>
                <span class="create-search-desc">{{ hitType(hit) === 'modpack' ? 'Модпак' : 'Мод' }}{{ hit.description ? ` · ${hit.description}` : '' }}</span>
              </span>
              <span class="create-search-action">
                {{ hitType(hit) === 'modpack' ? 'Установить и запустить' : 'Создать инстанс' }}
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6" /></svg>
              </span>
            </button>
          </div>
        </div>

        <div class="create-or"><span></span>или<span></span></div>

        <button class="create-option" type="button" :disabled="!!busy" @click="stage = 'custom'">
          <span class="create-option-icon">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M4 8h10M18 8h2M4 16h4M12 16h8" /><circle cx="16" cy="8" r="2" /><circle cx="10" cy="16" r="2" /></svg>
          </span>
          <span class="create-option-main">
            <strong>Пользовательская настройка</strong>
            <small>Начни с нуля: выбери загрузчик и версию игры.</small>
          </span>
        </button>
        <button class="create-option" type="button" :disabled="!!busy" @click="packInput?.click()">
          <span class="create-option-icon">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 16V4M7 9l5-5 5 5" /><path d="M4 20h16" /></svg>
          </span>
          <span class="create-option-main">
            <strong>Загрузить модпак</strong>
            <small>Установи модпак из файла .mrpack — игра запустится сразу.</small>
          </span>
        </button>
        <button class="create-option" type="button" :disabled="!!busy" @click="importInput?.click()">
          <span class="create-option-icon">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 4v12M7 11l5 5 5-5" /><path d="M4 20h16" /></svg>
          </span>
          <span class="create-option-main">
            <strong>Импортировать инстанс</strong>
            <small>Перенеси инстанс из ZIP-архива — игра запустится сразу.</small>
          </span>
        </button>
        <input ref="packInput" type="file" accept=".mrpack" hidden @change="onPackFile" />
        <input ref="importInput" type="file" accept=".zip" hidden @change="onImportFile" />
      </div>

      <!-- Этап 2: пользовательская настройка -->
      <div class="create-body" v-else>
        <div class="create-project" v-if="selectedProject">
          <img v-if="selectedProject.hit.icon_url" class="create-search-img" :src="selectedProject.hit.icon_url" alt="" />
          <span class="create-search-main">
            <span class="create-search-name">{{ selectedProject.hit.name }}</span>
            <span class="create-search-desc" v-if="projectVersionForSelection">Версия {{ stripMinecraftFormatting(projectVersionForSelection.versionNumber) }} установится в новый инстанс</span>
            <span class="create-search-desc" v-else>Нет версии проекта для {{ loaderLabel(loader) }} {{ mcVersion }}</span>
          </span>
          <button class="btn secondary small" type="button" :disabled="!!busy" @click="clearProject">Убрать</button>
        </div>

        <div class="create-name-row">
          <div class="create-icon-preview">
            <InstanceIcon :icon="icon" :size="124" />
            <button v-if="iconIsImage" class="create-icon-remove" type="button" aria-label="Убрать иконку" :disabled="!!busy" @click="icon = 'grass-block'">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
            </button>
          </div>
          <div class="create-name-col">
            <label class="field">Название
              <input type="text" v-model="name" placeholder="Введи название инстанса" :disabled="!!busy" @input="nameTouched = true" />
            </label>
            <label class="field">Группа
              <input type="text" v-model="group" placeholder="Без группы" maxlength="80" :disabled="!!busy" />
            </label>
            <div class="create-icon-actions">
              <button class="btn secondary small" type="button" :disabled="!!busy" @click="iconInput?.click()">Загрузить иконку</button>
              <button class="btn secondary small" type="button" :disabled="!!busy" @click="randomIcon">Случайная</button>
              <button class="btn secondary small" type="button" :disabled="!!busy" @click="iconPickerOpen = !iconPickerOpen">Выбрать</button>
            </div>
            <input ref="iconInput" type="file" accept="image/*" hidden @change="onIconFile" />
          </div>
        </div>
        <InstanceIconPicker v-if="iconPickerOpen" v-model="icon" />

        <label class="field">Версия игры
          <XdCombobox v-model="mcVersion" :options="gameVersionOptions" placeholder="Выбери версию игры" aria-label="Версия игры" :disabled="!!busy" />
        </label>

        <div class="field">
          <span>Загрузчик</span>
          <div class="create-chips" role="radiogroup" aria-label="Загрузчик">
            <button
              v-for="item in LOADERS"
              :key="item.value"
              type="button"
              class="create-chip"
              :class="{ selected: loader === item.value }"
              role="radio"
              :aria-checked="loader === item.value"
              :disabled="!!busy || (!!allowedLoaders && !allowedLoaders.has(item.value))"
              @click="loader = item.value"
            >
              <svg v-if="loader === item.value" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m5 13 4 4L19 7" /></svg>
              {{ item.label }}
            </button>
          </div>
        </div>

        <div class="field" v-if="loader !== 'vanilla'">
          <span>Версия загрузчика</span>
          <div class="create-loader-row">
            <XdSelect
              class="xd-select-field create-loader-select"
              aria-label="Версия загрузчика"
              v-model="loaderVersion"
              :options="loaderVersionOptions"
              :disabled="!!busy || loaderVersionsLoading || !loaderVersionOptions.length"
            />
            <div class="segmented create-stable" v-if="hasStableSplit">
              <button type="button" :class="{ active: stableOnly }" :disabled="!!busy" @click="stableOnly = true">Стабильные</button>
              <button type="button" :class="{ active: !stableOnly }" :disabled="!!busy" @click="stableOnly = false">Все</button>
            </div>
          </div>
          <small class="create-hint" v-if="loaderVersionsLoading">Загружаю версии {{ loaderLabel(loader) }}… Создание станет доступно после загрузки.</small>
          <small class="create-hint" v-else-if="loaderVersionError">Не удалось получить список версий: {{ loaderVersionError }}. <button class="text-btn" type="button" :disabled="!!busy" @click="fetchLoaderVersions">Повторить</button></small>
          <small class="create-hint" v-else-if="!loaderVersionOptions.length">Для Minecraft {{ mcVersion }} нет версий {{ loaderLabel(loader) }}. Выбери другую версию игры или другой загрузчик.</small>
        </div>
      </div>

      <div class="create-busy" v-if="busy">
        <span class="create-spinner" aria-hidden="true"></span>{{ busy }}
      </div>

      <div class="create-foot">
        <button class="btn secondary" type="button" v-if="stage === 'custom' && !partialInstance" :disabled="!!busy" @click="stage = 'setup'">← Назад</button>
        <span class="create-foot-spacer"></span>
        <button class="btn secondary" type="button" v-if="!partialInstance" :disabled="!!busy" @click="close">Отмена</button>
        <button class="btn secondary" type="button" v-if="partialInstance" @click="finishPartial(false)">Закрыть без запуска</button>
        <button class="btn" type="button" v-if="partialInstance" @click="finishPartial(true)">Запустить инстанс</button>
        <button class="btn" type="button" v-else-if="stage === 'custom'" :disabled="!canCreate" @click="createCustom">Создать и запустить</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.create-backdrop{position:fixed;inset:0;z-index:1000;display:grid;place-items:center;padding:20px;background:rgba(0,0,0,.6);backdrop-filter:blur(4px)}
.create-modal{width:min(640px,100%);max-height:calc(100vh - 40px);overflow-y:auto;padding:20px;border:1px solid rgba(var(--text-rgb),.10);border-radius:20px;background:rgba(var(--panel-rgb),1);box-shadow:0 24px 64px rgba(0,0,0,.45)}
.create-head{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-bottom:14px}
.create-head h2{margin:0;font-size:20px}
.create-close{display:grid;place-items:center;width:34px;height:34px;border:0;border-radius:10px;background:transparent;color:var(--muted);cursor:pointer}
.create-close:hover{background:rgba(var(--text-rgb),.07);color:var(--text)}
.create-close svg{width:18px;height:18px}
.create-error{margin:0 0 12px}
.create-body{display:flex;flex-direction:column;gap:14px}
.create-label{font-weight:650}
.create-search{position:relative}
.create-search-icon{position:absolute;left:12px;top:50%;width:18px;height:18px;transform:translateY(-50%);color:var(--muted);pointer-events:none}
.create-search input{width:100%;box-sizing:border-box;padding:11px 14px 11px 38px;border:1px solid rgba(var(--text-rgb),.12);border-radius:12px;background:rgba(var(--bg-rgb),.45);color:var(--text);font:inherit}
.create-search-menu{position:absolute;left:0;right:0;top:calc(100% + 6px);z-index:20;padding:6px;border:1px solid rgba(var(--text-rgb),.10);border-radius:14px;background:rgba(var(--panel-rgb),1);box-shadow:0 18px 44px rgba(0,0,0,.4)}
.create-search-empty{padding:10px 12px;color:var(--muted);font-size:14px}
.create-search-item{display:flex;align-items:center;gap:12px;width:100%;padding:8px;border:0;border-radius:10px;background:transparent;color:var(--text);text-align:left;cursor:pointer;font:inherit}
.create-search-item:hover{background:rgba(var(--text-rgb),.06)}
.create-search-img{width:40px;height:40px;flex:none;border-radius:10px;object-fit:cover}
.create-search-letter{display:grid;place-items:center;background:rgba(var(--accent-rgb),.18);color:var(--accent);font-weight:800}
.create-search-main{display:flex;flex:1;min-width:0;flex-direction:column;gap:2px}
.create-search-name{font-weight:650;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.create-search-desc{color:var(--muted);font-size:13px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.create-search-action{display:flex;align-items:center;gap:6px;flex:none;color:var(--muted);font-size:13px;font-weight:650;opacity:0;transition:opacity .15s}
.create-search-item:hover .create-search-action{opacity:1}
.create-search-action svg{width:16px;height:16px}
.create-or{display:flex;align-items:center;gap:12px;color:var(--muted);font-size:13px}
.create-or span{flex:1;height:1px;background:rgba(var(--text-rgb),.10)}
.create-option{display:flex;align-items:center;gap:14px;width:100%;padding:12px;border:0;border-radius:20px;background:rgba(var(--text-rgb),.05);box-shadow:inset 0 0 0 1px rgba(var(--text-rgb),.08),0 1px 2px rgba(0,0,0,.12);color:var(--text);text-align:left;cursor:pointer;font:inherit;transition:background .15s,transform .15s}
.create-option:hover:not(:disabled){background:rgba(var(--text-rgb),.08)}
.create-option:active:not(:disabled){transform:scale(.99)}
.create-option:disabled{opacity:.5;cursor:not-allowed}
.create-option-icon{display:grid;place-items:center;width:56px;height:56px;flex:none;border:1px solid rgba(var(--text-rgb),.10);border-radius:16px;color:var(--muted)}
.create-option-icon svg{width:30px;height:30px}
.create-option-main{display:flex;flex-direction:column;gap:3px}
.create-option-main strong{font-size:15px}
.create-option-main small{color:var(--muted);font-size:13px;line-height:1.45}
.create-project{display:flex;align-items:center;gap:12px;padding:10px 12px;border:1px solid rgba(var(--accent-rgb),.35);border-radius:14px;background:rgba(var(--accent-rgb),.08)}
.create-name-row{display:flex;gap:14px;align-items:flex-start}
.create-icon-preview{position:relative;width:124px;height:124px;flex:none}
.create-icon-preview :deep(.custom-emoji){width:124px;height:124px;border-radius:20px;overflow:hidden}
.create-icon-preview :deep(.instance-icon-img){width:100%;height:100%;object-fit:cover;display:block}
.create-icon-remove{position:absolute;right:6px;top:6px;display:grid;place-items:center;width:28px;height:28px;border:0;border-radius:9px;background:rgba(0,0,0,.45);color:#fff;cursor:pointer;opacity:0;transition:opacity .15s}
.create-icon-preview:hover .create-icon-remove,.create-icon-preview:focus-within .create-icon-remove,.create-icon-remove:focus-visible{opacity:1}
.create-icon-remove:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.create-icon-remove svg{width:15px;height:15px}
.create-name-col{display:flex;flex:1;min-width:0;flex-direction:column;gap:10px}
.create-icon-actions{display:flex;flex-wrap:wrap;gap:8px}
.create-chips{display:flex;flex-wrap:wrap;gap:8px;margin-top:6px}
.create-chip{display:inline-flex;align-items:center;gap:6px;padding:8px 16px;border:1px solid rgba(var(--text-rgb),.12);border-radius:999px;background:rgba(var(--text-rgb),.04);color:var(--text);font:inherit;font-weight:600;cursor:pointer;transition:background .15s,border-color .15s}
.create-chip svg{width:15px;height:15px;color:var(--accent)}
.create-chip:hover:not(:disabled){background:rgba(var(--text-rgb),.08)}
.create-chip.selected{background:rgba(var(--accent-rgb),.14);border-color:var(--accent)}
.create-chip:disabled{opacity:.45;cursor:not-allowed}
.create-loader-row{display:flex;gap:10px;align-items:center;margin-top:6px}
.create-loader-select{flex:1;min-width:0}
.create-stable{display:flex;flex:none}
.create-hint{display:block;margin-top:6px;color:var(--muted);font-size:13px;line-height:1.5}
.create-busy{display:flex;align-items:center;gap:10px;margin-top:16px;color:var(--muted);font-size:14px}
.create-spinner{width:16px;height:16px;flex:none;border:2px solid rgba(var(--text-rgb),.18);border-top-color:var(--accent);border-radius:50%;animation:create-spin .8s linear infinite}
@keyframes create-spin{to{transform:rotate(360deg)}}
.create-foot{display:flex;align-items:center;gap:10px;margin-top:18px}
.create-foot-spacer{flex:1}
@media (max-width:560px){.create-name-row{flex-direction:column}.create-search-action{display:none}}
</style>
