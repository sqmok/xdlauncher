// Общее состояние каталога (browse) в стиле Modrinth App: TabMods.vue — результаты,
// BrowseSidebar.vue — фильтры в правой панели. Логика фильтров повторяет
// packages/ui/src/utils/search.ts из code-main (new_filters для /v3/search).
import { computed, reactive } from 'vue';
import DOMPurify from 'dompurify';
import { state, api } from './api.js';
import { stripMinecraftFormatting } from './minecraftText.js';

const LS_KEY = 'xd-browse-prefs';
const TAGS_KEY = 'xd-browse-tags';
const prefs = (() => { try { return JSON.parse(localStorage.getItem(LS_KEY) || '{}'); } catch { return {}; } })();

export const PROJECT_TYPES = [
  { id: 'mod', label: 'Моды', sentence: 'модов' },
  { id: 'resourcepack', label: 'Ресурспаки', sentence: 'ресурспаков' },
  { id: 'datapack', label: 'Датапаки', sentence: 'датапаков' },
  { id: 'map', label: 'Карты', sentence: 'карт' },
  { id: 'shader', label: 'Шейдеры', sentence: 'шейдеров' },
  { id: 'modpack', label: 'Модпаки', sentence: 'модпаков' },
];

export const SOURCES = [
  { id: 'modrinth', label: 'Modrinth' },
  { id: 'minecraft-inside', label: 'Minecraft Inside' },
  { id: 'ruminecraft', label: 'RuMinecraft' },
  { id: 'curseforge', label: 'CurseForge' },
];
export const sourceLabel = (id) => SOURCES.find((s) => s.id === id)?.label || 'Modrinth';
export const isExternalSource = (id = browse.source) => id !== 'modrinth';
export const SOURCE_TYPES = {
  modrinth: ['mod', 'resourcepack', 'datapack', 'shader', 'modpack'],
  'minecraft-inside': ['mod', 'resourcepack', 'datapack', 'map', 'shader', 'modpack'],
  ruminecraft: ['mod', 'resourcepack', 'map', 'shader'],
  curseforge: ['mod', 'resourcepack', 'map', 'shader', 'modpack'],
};
export const sourceSupportsType = (type, source = browse.source) => (SOURCE_TYPES[source] || []).includes(type);

export const SORT_TYPES = [
  { id: 'relevance', label: 'Релевантность' },
  { id: 'downloads', label: 'Загрузки' },
  { id: 'follows', label: 'Подписчики' },
  { id: 'newest', label: 'Дата публикации' },
  { id: 'updated', label: 'Дата обновления' },
];

export const PER_PAGE = [5, 10, 15, 20, 50, 100];

export const browse = reactive({
  source: SOURCES.some((s) => s.id === prefs.source) ? prefs.source : 'modrinth',
  projectType: 'mod',
  query: '',
  sort: SORT_TYPES.some((s) => s.id === prefs.sort) ? prefs.sort : 'relevance',
  perPage: PER_PAGE.includes(prefs.perPage) ? prefs.perPage : 20,
  page: 1,
  displayMode: prefs.displayMode === 'grid' ? 'grid' : 'list',
  /** [{ type, option, negative }] — как FilterValue в Modrinth. */
  filters: [],
  /** Типы «предоставленных инстансом» фильтров, которые пользователь разблокировал. */
  overridden: [],
  showAllVersions: false,
  hideInstalled: false,
  hits: [],
  totalHits: 0,
  resultsStale: false,
  resultsSource: '',
  resultsType: '',
  resultsKey: '',
  searchWarning: '',
  loading: false,
  error: '',
  filtersOpen: false,
  tags: { categories: [], loaders: [], gameVersions: [] },
  tagsLoaded: false,
  instanceId: '',
  installed: {},
  installedInstanceId: '',
  installing: {},
  preparing: {},
  notice: null,
  openProjectId: '',
  project: null,
  tagsError: '',
});

export function savePrefs() {
  try { localStorage.setItem(LS_KEY, JSON.stringify({ source: browse.source, sort: browse.sort, perPage: browse.perPage, displayMode: browse.displayMode })); } catch { /* ignore */ }
}

// ---------- инстанс-цель ----------

export const targetInstance = computed(() =>
  state.instances.find((i) => i.id === browse.instanceId)
  || state.instances.find((i) => i.id === state.config?.selected_instance)
  || state.instances[0]
  || null);

const MOD_LOADERS = { fabric: 'fabric', forge: 'forge', neoforge: 'neoforge' };
export function instanceModLoader(instance = targetInstance.value) {
  return MOD_LOADERS[instance?.loader] || '';
}

/** Фильтры, которые «приходят» от инстанса (как providedFilters в Modrinth App). */
export const providedFilters = computed(() => {
  const inst = targetInstance.value;
  const pt = browse.projectType;
  if (!inst || pt === 'modpack' || pt === 'map') return [];
  const out = [];
  if (inst.mc_version) out.push({ type: 'game_version', option: inst.mc_version, negative: false });
  if (pt === 'mod' && instanceModLoader(inst)) out.push({ type: 'loader', option: instanceModLoader(inst), negative: false });
  return out;
});

export const activeProvided = computed(() => providedFilters.value.filter((f) => !browse.overridden.includes(f.type)));

let installedSeq = 0;
export async function refreshInstalled(instanceId = '') {
  if (browse.instanceId && !state.instances.some((i) => i.id === browse.instanceId)) browse.instanceId = '';
  const inst = instanceId ? state.instances.find((i) => i.id === instanceId) : targetInstance.value;
  const seq = ++installedSeq;
  if (!inst) { browse.installed = {}; browse.installedInstanceId = ''; return; }
  try {
    const result = await api.modrinthInstalled(inst.id);
    if (seq !== installedSeq || targetInstance.value?.id !== inst.id) return;
    browse.installed = result && typeof result === 'object' && !Array.isArray(result) ? result : {};
    browse.installedInstanceId = inst.id;
  } catch {
    if (seq !== installedSeq || targetInstance.value?.id !== inst.id) return;
    browse.installed = {};
    browse.installedInstanceId = inst.id;
  }
  if (browse.hideInstalled) browse.resultsStale = true;
}

// ---------- теги ----------

function sanitizeTags(raw) {
  const list = (value, key) => (Array.isArray(value) ? value.filter((item) => item && typeof item === 'object' && typeof item[key] === 'string' && item[key]) : []);
  return {
    categories: list(raw?.categories, 'name'),
    loaders: list(raw?.loaders, 'name'),
    gameVersions: list(raw?.gameVersions, 'version'),
  };
}
function cachedTags() {
  try {
    const tags = sanitizeTags(JSON.parse(localStorage.getItem(TAGS_KEY) || 'null'));
    if (tags.categories.length && tags.loaders.length && tags.gameVersions.length) return tags;
  } catch { /* ignore */ }
  return null;
}

let tagsTimer = 0;
let tagsAttempt = 0;
let tagsPromise = null;

export function loadTags({ manual = false } = {}) {
  if (manual) { tagsAttempt = 0; clearTimeout(tagsTimer); }
  if (browse.tagsLoaded) return Promise.resolve();
  if (tagsPromise) return tagsPromise;
  tagsPromise = (async () => {
    try {
      const [categories, loaders, gameVersions] = await Promise.all([
        api.modrinthTags('category'), api.modrinthTags('loader'), api.modrinthTags('game_version'),
      ]);
      const tags = sanitizeTags({ categories, loaders, gameVersions });
      if (!tags.categories.length || !tags.loaders.length || !tags.gameVersions.length) throw new Error('Источник вернул пустой список фильтров');
      browse.tags = tags;
      browse.tagsLoaded = true;
      browse.tagsError = '';
      tagsAttempt = 0;
      try { localStorage.setItem(TAGS_KEY, JSON.stringify(browse.tags)); } catch { /* ignore */ }
    } catch (e) {
      const cached = cachedTags();
      if (cached) {
        browse.tags = cached;
        browse.tagsLoaded = true;
        browse.tagsError = '';
        return;
      }
      browse.tagsError = friendlyError(e);
      if (tagsAttempt < 2) {
        tagsAttempt += 1;
        clearTimeout(tagsTimer);
        tagsTimer = setTimeout(() => { browse.tagsError = ''; loadTags(); }, 1600 * tagsAttempt);
      }
    }
  })().finally(() => { tagsPromise = null; });
  return tagsPromise;
}

const HEADER_NAMES = { categories: 'Категории', features: 'Особенности', resolutions: 'Разрешение', 'performance impact': 'Нагрузка на ПК' };
const CATEGORY_NAMES = {
  adventure: 'Приключения', cursed: 'Проклятое', decoration: 'Декор', economy: 'Экономика', equipment: 'Снаряжение', food: 'Еда',
  'game-mechanics': 'Механики', library: 'Библиотека', magic: 'Магия', management: 'Управление', minigame: 'Мини-игры', mobs: 'Мобы',
  optimization: 'Оптимизация', social: 'Социальное', storage: 'Хранение', technology: 'Технологии', transportation: 'Транспорт',
  utility: 'Утилиты', worldgen: 'Генерация мира', audio: 'Звук', blocks: 'Блоки', combat: 'Бой', 'core-shaders': 'Core-шейдеры',
  entities: 'Сущности', environment: 'Окружение', fonts: 'Шрифты', gui: 'Интерфейс', items: 'Предметы', locale: 'Локализация',
  modded: 'Для модов', models: 'Модели', realistic: 'Реализм', simplistic: 'Простое', themed: 'Тематическое', tweaks: 'Улучшения',
  'vanilla-like': 'Как в ванилле', atmosphere: 'Атмосфера', bloom: 'Bloom', cartoon: 'Мультяшное', 'colored-lighting': 'Цветной свет',
  fantasy: 'Фэнтези', foliage: 'Листва', 'path-tracing': 'Трассировка путей', pbr: 'PBR', reflections: 'Отражения',
  'semi-realistic': 'Полуреализм', shadows: 'Тени', screenshot: 'Для скриншотов', high: 'Высокая', medium: 'Средняя', low: 'Низкая',
  potato: 'Слабый ПК', challenging: 'Хардкор', 'kitchen-sink': 'Всё и сразу', lightweight: 'Лёгкие', multiplayer: 'Мультиплеер',
  quests: 'Квесты', 'game map': 'Карта', puzzle: 'Головоломки', creation: 'Творчество', survival: 'Выживание',
  parkour: 'Паркур', horror: 'Хоррор', 'adventure map': 'Приключенческая карта', 'creation map': 'Карта для творчества',
  'survival map': 'Карта на выживание', 'parkour map': 'Паркур-карта', 'puzzle map': 'Карта-головоломка',
};
const LOADER_NAMES = { fabric: 'Fabric', forge: 'Forge', neoforge: 'NeoForge', quilt: 'Quilt', liteloader: 'LiteLoader', modloader: 'Risugami\'s ModLoader', rift: 'Rift', babric: 'Babric', 'bta-babric': 'BTA (Babric)', 'legacy-fabric': 'Legacy Fabric', nilloader: 'NilLoader', ornithe: 'Ornithe', 'java-agent': 'Java Agent', iris: 'Iris', optifine: 'OptiFine', canvas: 'Canvas', vanilla: 'Vanilla Shader', minecraft: 'Minecraft', datapack: 'Датапак' };

export const formatCategory = (name) => {
  const value = String(name || '');
  if (!value) return '';
  return CATEGORY_NAMES[value.toLowerCase()] || (value.charAt(0).toUpperCase() + value.slice(1)).replace(/-/g, ' ');
};
export const formatLoader = (name) => LOADER_NAMES[name] || formatCategory(name);
export const formatProjectType = (id) => PROJECT_TYPES.find((t) => t.id === id)?.label || id;

/** SVG-иконки тегов приходят строкой от Modrinth: пропускаем только чистый SVG. */
const iconCache = new Map();
export function safeSvg(svg) {
  if (!svg || typeof svg !== 'string') return '';
  if (iconCache.has(svg)) return iconCache.get(svg);
  const clean = DOMPurify.sanitize(svg, { USE_PROFILES: { svg: true, svgFilters: false } });
  iconCache.set(svg, clean);
  if (iconCache.size > 200) iconCache.delete(iconCache.keys().next().value);
  return clean;
}
const tagIconMap = computed(() => {
  const m = {};
  for (const t of browse.tags.categories) if (t.icon) m[t.name] = t.icon;
  for (const t of browse.tags.loaders) if (t.icon) m[t.name] = t.icon;
  return m;
});
export const tagIcon = (name) => safeSvg(tagIconMap.value[name]);

// ---------- типы фильтров для сайдбара ----------

const DEFAULT_LOADERS = { mod: ['fabric', 'forge', 'neoforge', 'quilt'], shader: ['iris', 'optifine'] };

export const filterTypes = computed(() => {
  const pt = browse.projectType;
  const types = [];
  // Внешние источники не отдают теги Modrinth: только версия игры и загрузчик.
  if (browse.source !== 'modrinth') {
    if (pt === 'mod') types.push({ id: 'loader', name: 'Загрузчик', supportsExclude: false, options: ['fabric', 'forge', 'neoforge', 'quilt'].map((id) => ({ id, name: formatLoader(id), icon: id })) });
    if (pt === 'shader') types.push({ id: 'loader', name: 'Платформа', supportsExclude: false, options: ['iris', 'optifine'].map((id) => ({ id, name: formatLoader(id), icon: id })) });
    const versions = browse.tags.gameVersions.filter((v) => browse.showAllVersions || v.version_type === 'release').map((v) => ({ id: v.version, name: v.version }));
    types.push({ id: 'game_version', name: 'Версия игры', supportsExclude: false, searchable: true, scrollable: true, toggleAll: true, options: versions });
    return types;
  }
  if (pt === 'mod' || pt === 'modpack') {
    types.push({ id: 'environment', name: 'Окружение', supportsExclude: false, options: [
      { id: 'client', name: 'Клиент' }, { id: 'server', name: 'Сервер' },
    ] });
  }
  const loaders = browse.tags.loaders.filter((l) => {
    const s = l.supported_project_types || [];
    if (pt === 'mod') return s.includes('mod') && !s.includes('plugin') && !s.includes('datapack');
    if (pt === 'shader') return s.includes('shader');
    if (pt === 'modpack') return s.includes('modpack');
    return false;
  }).map((l) => ({ id: l.name, name: formatLoader(l.name), icon: l.name }));
  if (loaders.length) {
    const defaults = DEFAULT_LOADERS[pt];
    types.push({ id: 'loader', name: 'Загрузчик', supportsExclude: true, options: loaders,
      defaultOptions: defaults ? loaders.filter((o) => defaults.includes(o.id)).map((o) => o.id) : null });
  }
  const versions = browse.tags.gameVersions
    .filter((v) => browse.showAllVersions || v.version_type === 'release')
    .map((v) => ({ id: v.version, name: v.version }));
  types.push({ id: 'game_version', name: 'Версия игры', supportsExclude: false, searchable: true, scrollable: true, toggleAll: true, options: versions });

  const categoryType = pt === 'datapack' ? 'mod' : pt;
  const headers = {};
  for (const c of browse.tags.categories) {
    if (c.project_type !== categoryType) continue;
    (headers[c.header] ||= []).push({ id: c.name, name: formatCategory(c.name), icon: c.name, header: c.header });
  }
  const order = ['categories', 'features', 'resolutions', 'performance impact'];
  for (const header of Object.keys(headers).sort((a, b) => order.indexOf(a) - order.indexOf(b))) {
    const opts = headers[header];
    if (header === 'resolutions') opts.sort((a, b) => parseInt(a.id, 10) - parseInt(b.id, 10));
    else if (header === 'performance impact') opts.sort((a, b) => ['potato', 'low', 'medium', 'high', 'screenshot'].indexOf(a.id) - ['potato', 'low', 'medium', 'high', 'screenshot'].indexOf(b.id));
    else opts.sort((a, b) => a.name.localeCompare(b.name, 'ru'));
    types.push({ id: `category_${header}`, name: HEADER_NAMES[header] || formatCategory(header), supportsExclude: true, options: opts, method: header === 'resolutions' ? 'or' : 'and' });
  }
  types.push({ id: 'license', name: 'Лицензия', supportsExclude: true, options: [{ id: 'open_source', name: 'Открытый код' }] });
  return types;
});

// ---------- работа с фильтрами ----------

export function filterState(type, option) {
  const f = browse.filters.find((x) => x.type === type && x.option === option);
  return f ? (f.negative ? 'exclude' : 'include') : 'none';
}

export function setFilter(type, option, mode) {
  const single = browse.source !== 'modrinth' && (type === 'loader' || type === 'game_version');
  browse.filters = browse.filters.filter((x) => (single ? x.type !== type : !(x.type === type && x.option === option)));
  if (mode === 'include' || mode === 'exclude') browse.filters.push({ type, option, negative: mode === 'exclude' });
  browse.page = 1;
}

export function toggleFilter(type, option) {
  setFilter(type, option, filterState(type, option) === 'none' ? 'include' : 'none');
}

export function clearFilters() {
  browse.filters = [];
  browse.page = 1;
}

function invalidateResults() {
  browse.hits = [];
  browse.totalHits = 0;
  browse.resultsStale = true;
  browse.error = '';
  browse.project = null;
}

export function setProjectType(id) {
  if (!PROJECT_TYPES.some((t) => t.id === id) || browse.projectType === id) return;
  browse.projectType = id;
  browse.filters = [];
  browse.overridden = [];
  browse.page = 1;
  browse.openProjectId = '';
  invalidateResults();
}

export function setSource(id) {
  if (!SOURCES.some((s) => s.id === id) || browse.source === id) return;
  browse.source = id;
  if (!sourceSupportsType(browse.projectType, id)) browse.projectType = 'mod';
  browse.filters = [];
  browse.overridden = [];
  browse.page = 1;
  browse.openProjectId = '';
  invalidateResults();
  savePrefs();
}

/** Выбранные версия игры и загрузчик (фильтры + предоставленные инстансом) — для внешних источников. */
export function externalSelection() {
  const find = (type) => activeProvided.value.find((f) => f.type === type)?.option
    || browse.filters.find((f) => f.type === type && !f.negative)?.option || '';
  return { gameVersion: find('game_version'), loader: find('loader') };
}

export const optionLabel = (type, option) => {
  if (type === 'loader') return formatLoader(option);
  if (type === 'environment') return option === 'client' ? 'Клиент' : 'Сервер';
  if (type === 'license') return 'Открытый код';
  if (type === 'game_version') return option;
  return formatCategory(option);
};

function fmt(value) { return value === 'true' || value === 'false' ? value : `\`${String(value).replace(/`/g, '')}\``; }

/** Строка new_filters — порт newFilters из search.ts. */
export const newFilters = computed(() => {
  const provided = activeProvided.value;
  const user = browse.filters.filter((f) => !provided.some((p) => p.type === f.type));
  const all = [...user, ...provided];
  const parts = [];
  const orGroups = {};
  const negative = {};
  for (const f of all) {
    if (f.type === 'environment') continue;
    let field; let method;
    if (f.type === 'game_version') { field = 'game_versions'; method = 'or'; }
    else if (f.type === 'loader') { field = 'categories'; method = 'or'; }
    else if (f.type === 'license') { field = 'open_source'; method = 'and'; }
    else if (f.type.startsWith('category_')) { field = 'categories'; method = f.type === 'category_resolutions' ? 'or' : 'and'; }
    else continue;
    const value = f.type === 'license' ? 'true' : f.option;
    if (f.negative) {
      if (f.type === 'license') parts.push('open_source = false');
      else (negative[field] ||= []).push(value);
    } else if (method === 'or') {
      (orGroups[f.type] ||= { field, values: [] }).values.push(value);
    } else {
      parts.push(`${field} = ${fmt(value)}`);
    }
  }
  for (const { field, values } of Object.values(orGroups)) {
    parts.push(values.length === 1 ? `${field} = ${fmt(values[0])}` : `${field} IN [${values.map(fmt).join(', ')}]`);
  }
  for (const [field, values] of Object.entries(negative)) parts.push(`${field} NOT IN [${values.map(fmt).join(', ')}]`);

  const client = all.some((f) => f.type === 'environment' && f.option === 'client');
  const server = all.some((f) => f.type === 'environment' && f.option === 'server');
  let env = [];
  if (client && server) env = ['client_only_server_optional', 'server_only_client_optional', 'client_and_server', 'client_or_server', 'client_or_server_prefers_both'];
  else if (client) env = ['client_only', 'client_only_server_optional', 'client_or_server_prefers_both', 'client_or_server'];
  else if (server) env = ['server_only', 'dedicated_server_only', 'server_only_client_optional', 'client_or_server_prefers_both', 'client_or_server'];
  if (env.length) parts.push(`(${env.map((e) => `environment = ${fmt(e)}`).join(' OR ')})`);

  parts.push(`project_types = ${fmt(browse.projectType)}`);

  if (browse.hideInstalled && browse.installedInstanceId === targetInstance.value?.id) {
    const ids = [...new Set(Object.values(browse.installed).filter((e) => e?.project_type === browse.projectType && e?.project_id).map((e) => e.project_id))];
    if (ids.length) parts.push(`project_id NOT IN [${ids.map(fmt).join(', ')}]`);
  }
  return parts.join(' AND ');
});

export const pageCount = computed(() => Math.max(1, Math.ceil(Math.min(browse.totalHits, 10000) / browse.perPage)));

export function friendlyError(e) {
  const s = stripMinecraftFormatting(String(e || ''));
  if (/timed out|timeout|error sending request|error trying to connect|connection|dns|tls|certificate/i.test(s)) {
    return 'Источник не отвечает. Проверь интернет и попробуй ещё раз.';
  }
  if (/429|too many requests/i.test(s)) return 'Источник ограничил частоту запросов. Подожди пару секунд и повтори.';
  if (/\b5\d\d\b|bad gateway|service unavailable/i.test(s)) return 'Серверы источника временно недоступны. Попробуй через минуту.';
  return s.replace(/^.*Error\b[:\s]*/, '');
}

let searchSeq = 0;
let searchRetryTimer = 0;

function normalizeHits(raw) {
  return (Array.isArray(raw) ? raw : []).filter((hit) => hit && typeof hit === 'object' && hit.project_id).map((hit) => ({
    ...hit,
    name: stripMinecraftFormatting(hit.name),
    summary: stripMinecraftFormatting(hit.summary),
    author: stripMinecraftFormatting(hit.author),
    organization: stripMinecraftFormatting(hit.organization),
  }));
}

export async function runSearch({ retry = 0 } = {}) {
  const seq = ++searchSeq;
  const context = {
    source: browse.source,
    projectType: browse.projectType,
    query: browse.query,
    sort: browse.sort,
    page: browse.page,
    perPage: browse.perPage,
    hideInstalled: browse.hideInstalled,
    installedInstanceId: browse.installedInstanceId,
    targetInstanceId: targetInstance.value?.id || '',
    filters: newFilters.value,
    external: externalSelection(),
  };
  const contextKey = JSON.stringify(context);
  const sourceOrTypeChanged = browse.resultsSource !== context.source || browse.resultsType !== context.projectType;
  if (sourceOrTypeChanged) { browse.hits = []; browse.totalHits = 0; browse.resultsKey = ''; }
  // Старые карточки нельзя устанавливать, пока поиск по новому контексту
  // (запрос/фильтр/страница/целевой инстанс) не завершился успешно.
  browse.resultsStale = browse.resultsKey !== contextKey;
  browse.loading = true;
  browse.error = '';
  browse.searchWarning = '';
  try {
    let hits;
    let totalHits;
    if (context.source === 'modrinth') {
      const r = await api.modrinthBrowse(context.query, context.filters, context.sort, (context.page - 1) * context.perPage, context.perPage);
      if (seq !== searchSeq) return;
      hits = normalizeHits(r?.hits);
      totalHits = Math.max(0, Number(r?.total_hits) || 0);
    } else if (context.hideInstalled && context.installedInstanceId && context.installedInstanceId === context.targetInstanceId) {
      // Внешние источники не умеют исключать установленные на сервере:
      // догружаем страницы источника и собираем окно запрошенной страницы,
      // чтобы фильтрация не создавала пустых/коротких страниц и дублей.
      const installedIds = new Set(Object.keys(browse.installed));
      const matchingInstalled = Object.values(browse.installed).filter((e) => e?.project_type === context.projectType && e?.project_id).length;
      const start = (context.page - 1) * context.perPage;
      const needed = start + context.perPage;
      const collected = [];
      const seen = new Set();
      let sourceTotal = 0;
      let exhausted = false;
      const maxSourcePages = 50;
      for (let sourcePage = 1; sourcePage <= maxSourcePages && collected.length < needed; sourcePage += 1) {
        const r = await api.sourceBrowse(context.source, context.projectType, context.query, sourcePage, context.perPage, context.sort, context.external.gameVersion, context.external.loader);
        if (seq !== searchSeq) return;
        sourceTotal = Math.max(0, Number(r?.total_hits) || 0);
        const pageHits = normalizeHits(r?.hits);
        if (!pageHits.length) { exhausted = true; break; }
        for (const hit of pageHits) {
          if (installedIds.has(hit.project_id) || seen.has(hit.project_id)) continue;
          seen.add(hit.project_id);
          collected.push(hit);
        }
        if (sourcePage * context.perPage >= sourceTotal) { exhausted = true; break; }
        if (sourcePage === maxSourcePages && collected.length < needed) {
          browse.searchWarning = 'Скрытие установленных: проверены первые 50 страниц источника. Для точной пагинации глубже нужен backend-фильтр.';
        }
      }
      hits = collected.slice(start, needed);
      totalHits = exhausted ? collected.length : Math.max(collected.length, sourceTotal - matchingInstalled);
    } else {
      const r = await api.sourceBrowse(context.source, context.projectType, context.query, context.page, context.perPage, context.sort, context.external.gameVersion, context.external.loader);
      if (seq !== searchSeq) return;
      hits = normalizeHits(r?.hits);
      totalHits = Math.max(0, Number(r?.total_hits) || 0);
    }
    browse.hits = hits;
    browse.totalHits = totalHits;
    browse.resultsSource = context.source;
    browse.resultsType = context.projectType;
    browse.resultsKey = contextKey;
    browse.resultsStale = context.hideInstalled && context.installedInstanceId !== context.targetInstanceId;
    const maxPage = Math.max(1, Math.ceil(Math.min(browse.totalHits, 10000) / context.perPage));
    if (browse.totalHits > 0 && browse.page > maxPage) browse.page = maxPage;
  } catch (e) {
    if (seq !== searchSeq) return;
    browse.error = friendlyError(e);
    if (sourceOrTypeChanged) {
      browse.hits = [];
      browse.totalHits = 0;
      browse.resultsSource = context.source;
      browse.resultsType = context.projectType;
      browse.resultsKey = '';
    }
    browse.resultsStale = browse.resultsKey !== contextKey;
    if (context.source === 'modrinth' && retry < 1) {
      clearTimeout(searchRetryTimer);
      searchRetryTimer = setTimeout(() => {
        if (seq === searchSeq && !browse.openProjectId && browse.source === context.source && browse.projectType === context.projectType && browse.query === context.query && browse.page === context.page) runSearch({ retry: retry + 1 });
      }, 1400);
    }
  } finally {
    if (seq === searchSeq) browse.loading = false;
  }
}

// ---------- форматирование ----------

const compact = new Intl.NumberFormat('ru-RU', { notation: 'compact', maximumFractionDigits: 1 });
export const formatNumber = (n) => compact.format(Number(n) || 0);
const rtf = new Intl.RelativeTimeFormat('ru', { numeric: 'auto' });
export function formatAgo(date) {
  if (!date) return '';
  const t = new Date(date).getTime();
  if (!Number.isFinite(t)) return '';
  const diff = (t - Date.now()) / 1000;
  const units = [['year', 31536000], ['month', 2592000], ['week', 604800], ['day', 86400], ['hour', 3600], ['minute', 60]];
  for (const [unit, sec] of units) if (Math.abs(diff) >= sec) return rtf.format(Math.round(diff / sec), unit);
  return 'только что';
}
export function formatDate(date) {
  if (!date) return '';
  const value = new Date(date);
  return Number.isFinite(value.getTime()) ? value.toLocaleDateString('ru-RU', { day: 'numeric', month: 'long', year: 'numeric' }) : '';
}
export function projectColor(color) {
  if (color === null || color === undefined || color === '') return '';
  const n = Number(color);
  if (!Number.isFinite(n)) return '';
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}
export function formatBytes(bytes) {
  const n = Math.max(0, Number(bytes) || 0);
  if (n < 1024) return `${n} Б`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} КБ`;
  return `${(n / 1024 / 1024).toFixed(1)} МБ`;
}
