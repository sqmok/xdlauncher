<script setup>
// Правая панель каталога: фильтры (SearchSidebarFilter / SearchFilterOption из Modrinth App)
// или, если открыт проект, сведения о нём (совместимость, ссылки, авторы, детали).
import { computed, reactive } from 'vue';
import { api } from '../api.js';
import {
  activeProvided, browse, filterState, filterTypes, formatDate, formatLoader, loadTags, providedFilters, setFilter, tagIcon, targetInstance,
} from '../browseState.js';
import { notify } from '../browseActions.js';
import { stripMinecraftFormatting } from '../minecraftText.js';

const ui = reactive({ collapsed: {}, search: {}, expanded: {} });

function isLocked(typeId) { return activeProvided.value.some((p) => p.type === typeId); }
function providedFor(typeId) { return providedFilters.value.find((p) => p.type === typeId); }
function unlock(typeId) { browse.resultsStale = true; if (!browse.overridden.includes(typeId)) browse.overridden = [...browse.overridden, typeId]; browse.page = 1; }
function relock(typeId) { browse.resultsStale = true; browse.overridden = browse.overridden.filter((t) => t !== typeId); browse.page = 1; }

function visibleOptions(type) {
  let opts = type.options;
  const q = (ui.search[type.id] || '').trim().toLowerCase();
  if (q) opts = opts.filter((o) => o.name.toLowerCase().includes(q));
  if (type.defaultOptions && !ui.expanded[type.id] && !q) {
    const selected = new Set(browse.filters.filter((f) => f.type === type.id).map((f) => f.option));
    opts = opts.filter((o) => type.defaultOptions.includes(o.id) || selected.has(o.id));
  }
  return opts;
}
function selectedCount(type) { return browse.filters.filter((f) => f.type === type.id).length; }
function clearType(type) { browse.resultsStale = true; browse.filters = browse.filters.filter((f) => f.type !== type.id); browse.page = 1; }
function onOption(type, option) {
  if (isLocked(type.id)) return;
  browse.resultsStale = true;
  const s = filterState(type.id, option.id);
  setFilter(type.id, option.id, s === 'none' ? 'include' : 'none');
}
function onExclude(type, option) {
  if (isLocked(type.id)) return;
  browse.resultsStale = true;
  setFilter(type.id, option.id, filterState(type.id, option.id) === 'exclude' ? 'none' : 'exclude');
}
function retryTags() {
  browse.tagsLoaded = false;
  browse.tagsError = '';
  loadTags({ manual: true });
}

// ---------- режим проекта ----------
const p = computed(() => browse.project);
function safeHttpUrl(value) {
  try {
    const url = new URL(String(value || ''));
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.href : '';
  } catch { return ''; }
}
const links = computed(() => {
  const x = p.value;
  if (!x) return [];
  const out = [];
  if (x.external_url) out.push({ label: `Открыть на ${x.external_name || 'источнике'}`, url: x.external_url });
  if (x.issues_url) out.push({ label: 'Сообщить о проблеме', url: x.issues_url });
  if (x.source_url) out.push({ label: 'Исходный код', url: x.source_url });
  if (x.wiki_url) out.push({ label: 'Вики', url: x.wiki_url });
  if (x.discord_url) out.push({ label: 'Discord', url: x.discord_url });
  for (const d of x.donation_urls || []) out.push({ label: `Поддержать (${d.platform || d.id})`, url: d.url });
  return out.map((link) => ({ ...link, url: safeHttpUrl(link.url) })).filter((link) => link.url);
});
const env = computed(() => {
  const x = p.value;
  if (!x) return '';
  const c = x.client_side; const s = x.server_side;
  if (c === 'required' && s === 'required') return 'Клиент и сервер';
  if (c !== 'unsupported' && s === 'unsupported') return 'Только клиент';
  if (c === 'unsupported' && s !== 'unsupported') return 'Только сервер';
  if (c === 'optional' && s === 'optional') return 'Клиент или сервер';
  if (c === 'required') return 'Клиент (сервер по желанию)';
  if (s === 'required') return 'Сервер (клиент по желанию)';
  return '';
});
const versionSummary = computed(() => {
  const list = (p.value?.game_versions || []).filter((v) => /^\d+(\.\d+)*$/.test(v));
  if (!list.length) return [];
  // Группируем по мажорной версии: 1.21.x, 1.20.x …
  const groups = new Map();
  for (const v of list) {
    const key = v.split('.').slice(0, 2).join('.');
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(v);
  }
  return [...groups.entries()].reverse().slice(0, 14).map(([key, versions]) => (versions.length > 1 ? `${key}.x` : versions[0]));
});
const license = computed(() => p.value?.license?.name || p.value?.license?.id || '');
function open(url) {
  const safe = safeHttpUrl(url);
  if (!safe) { notify('error', 'Ссылка источника имеет неподдерживаемый адрес.'); return; }
  api.openUrl(safe).catch((e) => notify('error', String(e)));
}
</script>

<template>
  <div class="browse-sidebar" :class="{ open: browse.filtersOpen }">
    <div class="bs-mobile-head">
      <strong>{{ browse.openProjectId ? 'О проекте' : 'Фильтры' }}</strong>
      <button type="button" aria-label="Закрыть" @click="browse.filtersOpen = false"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
    </div>

    <template v-if="browse.openProjectId">
      <template v-if="p">
        <section class="bs-card">
          <h3>Совместимость</h3>
          <div class="bs-sub">Minecraft: Java Edition</div>
          <div class="bs-pills"><span class="bs-pill" v-for="v in versionSummary" :key="v">{{ v }}</span></div>
          <template v-if="p.loaders?.length">
            <div class="bs-sub">Платформы</div>
            <div class="bs-pills"><span class="bs-pill" v-for="l in p.loaders" :key="l"><i v-if="tagIcon(l)" v-html="tagIcon(l)"></i>{{ formatLoader(l) }}</span></div>
          </template>
          <template v-if="env">
            <div class="bs-sub">Окружение</div>
            <div class="bs-pills"><span class="bs-pill">{{ env }}</span></div>
          </template>
        </section>
        <section class="bs-card" v-if="links.length">
          <h3>Ссылки</h3>
          <button v-for="l in links" :key="l.url" class="bs-link" type="button" @click="open(l.url)">{{ stripMinecraftFormatting(l.label) }} <span aria-hidden="true">↗</span></button>
        </section>
        <section class="bs-card" v-if="p.members?.length">
          <h3>Авторы</h3>
          <div class="bs-member" v-for="m in p.members" :key="m.user?.id || m.user?.username">
            <img v-if="m.user?.avatar_url" :src="m.user.avatar_url" alt="" />
            <span v-else class="bs-member-ph">{{ stripMinecraftFormatting(m.user?.username || '?').charAt(0).toUpperCase() }}</span>
            <span><strong>{{ stripMinecraftFormatting(m.user?.username) }}</strong><small>{{ stripMinecraftFormatting(m.role) }}</small></span>
          </div>
        </section>
        <section class="bs-card">
          <h3>Подробности</h3>
          <div class="bs-detail" v-if="p.external_name"><span>Источник</span><strong>{{ stripMinecraftFormatting(p.external_name) }}</strong></div>
          <div class="bs-detail" v-if="license"><span>Лицензия</span><strong>{{ stripMinecraftFormatting(license) }}</strong></div>
          <div class="bs-detail" v-if="p.published"><span>Опубликован</span><strong>{{ formatDate(p.published) }}</strong></div>
          <div class="bs-detail" v-if="p.updated"><span>Обновлён</span><strong>{{ formatDate(p.updated) }}</strong></div>
        </section>
      </template>
      <section class="bs-card" v-else><p class="bs-muted">Загружаю сведения…</p></section>
    </template>

    <template v-else>
      <div class="bs-locked" v-if="browse.tagsError">
        <span>Фильтры не загрузились</span>
        <button type="button" @click="retryTags">Повторить</button>
      </div>

      <label class="bs-check bs-hide-installed" v-if="browse.projectType !== 'modpack' && targetInstance">
        <input type="checkbox" v-model="browse.hideInstalled" @change="browse.resultsStale = true; browse.page = 1" />
        <span>Скрыть установленное</span>
      </label>

      <section v-for="type in filterTypes" :key="type.id" class="bs-filter" :class="{ collapsed: ui.collapsed[type.id] }">
        <button class="bs-filter-head" type="button" :aria-expanded="!ui.collapsed[type.id]" @click="ui.collapsed[type.id] = !ui.collapsed[type.id]">
          <span>{{ stripMinecraftFormatting(type.name) }}</span>
          <small v-if="selectedCount(type) && !isLocked(type.id)">{{ selectedCount(type) }}</small>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6" /></svg>
        </button>
        <div class="bs-filter-body" v-show="!ui.collapsed[type.id]">
          <div v-if="isLocked(type.id)" class="bs-locked">
            <span>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></svg>
              {{ stripMinecraftFormatting(type.id === 'loader' ? formatLoader(providedFor(type.id)?.option) : providedFor(type.id)?.option) }} — из инстанса
            </span>
            <button type="button" @click="unlock(type.id)">Снять</button>
          </div>
          <template v-else>
            <button v-if="providedFor(type.id)" type="button" class="bs-relock" @click="relock(type.id)">Вернуть фильтр инстанса</button>
            <input v-if="type.searchable" v-model="ui.search[type.id]" class="bs-search" type="text" :placeholder="`Найти: ${type.name.toLowerCase()}`" />
            <div class="bs-options" :class="{ scrollable: type.scrollable }">
              <div
                v-for="o in visibleOptions(type)" :key="o.id"
                class="bs-option" :class="filterState(type.id, o.id)"
              >
                <button type="button" class="bs-option-main" @click="onOption(type, o)">
                  <span class="bs-box" aria-hidden="true">
                    <svg v-if="filterState(type.id, o.id) === 'include'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
                    <svg v-else-if="filterState(type.id, o.id) === 'exclude'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M6 12h12" /></svg>
                  </span>
                  <i v-if="o.icon && tagIcon(o.icon)" class="bs-icon" v-html="tagIcon(o.icon)"></i>
                  <span class="bs-option-name">{{ stripMinecraftFormatting(o.name) }}</span>
                </button>
                <button v-if="type.supportsExclude" type="button" class="bs-exclude" :title="filterState(type.id, o.id) === 'exclude' ? 'Убрать исключение' : 'Исключить'" :aria-label="`${filterState(type.id, o.id) === 'exclude' ? 'Убрать исключение' : 'Исключить'}: ${stripMinecraftFormatting(o.name)}`" :aria-pressed="filterState(type.id, o.id) === 'exclude'" @click="onExclude(type, o)">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="12" cy="12" r="8" /><path d="m6.5 17.5 11-11" /></svg>
                </button>
              </div>
              <p class="bs-muted" v-if="!visibleOptions(type).length">{{ browse.tagsLoaded ? 'Ничего не найдено' : 'Загрузка…' }}</p>
            </div>
            <button v-if="type.defaultOptions && !ui.search[type.id]" type="button" class="bs-more" @click="ui.expanded[type.id] = !ui.expanded[type.id]">
              {{ ui.expanded[type.id] ? 'Показать меньше' : 'Показать больше' }}
            </button>
            <label v-if="type.toggleAll" class="bs-check small">
              <input type="checkbox" v-model="browse.showAllVersions" />
              <span>Показать все версии</span>
            </label>
            <button v-if="selectedCount(type)" type="button" class="bs-more" @click="clearType(type)">Сбросить</button>
          </template>
        </div>
      </section>
    </template>
  </div>
</template>
