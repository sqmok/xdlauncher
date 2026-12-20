<script setup>
// Каталог как browse-раздел Modrinth App (layouts/shared/browse-tab/layout.vue):
// табы типов → поиск → сортировка/кол-во/вид/пагинация → чипы фильтров → карточки.
// Фильтры — в правой панели (BrowseSidebar.vue), детали проекта — ProjectPage.vue.
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { state } from '../api.js';
import {
  PER_PAGE, PROJECT_TYPES, SORT_TYPES, SOURCES, activeProvided, browse, clearFilters, loadTags, newFilters, optionLabel,
  pageCount, refreshInstalled, runSearch, savePrefs, setFilter, setProjectType, setSource, sourceLabel, sourceSupportsType, targetInstance,
} from '../browseState.js';
import { isInstalled, isInstalling, quickInstall } from '../browseActions.js';
import InstanceIcon from './InstanceIcon.vue';
import ProjectCard from './ProjectCard.vue';
import ProjectPage from './ProjectPage.vue';
import XdSelect from './XdSelect.vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

const searchInput = ref(null);
const typeInfo = computed(() => PROJECT_TYPES.find((t) => t.id === browse.projectType) || PROJECT_TYPES[0]);
const sortOptions = computed(() => SORT_TYPES.map((s) => ({ value: s.id, label: s.label })));
const perPageOptions = computed(() => PER_PAGE.map((n) => ({ value: n, label: String(n) })));
const instanceOptions = computed(() => state.instances.map((i) => ({ value: i.id, label: `${i.name} — ${i.loader} ${i.mc_version}` })));

const userChips = computed(() => browse.filters
  .filter((f) => !activeProvided.value.some((p) => p.type === f.type))
  .map((f) => ({ ...f, label: optionLabel(f.type, f.option) })));
const providedChips = computed(() => activeProvided.value.map((f) => ({ ...f, label: optionLabel(f.type, f.option) })));

function pages(current, count) {
  if (count <= 7) return Array.from({ length: count }, (_, i) => i + 1);
  if (current <= 4) return [1, 2, 3, 4, 5, '…', count];
  if (current >= count - 3) return [1, '…', count - 4, count - 3, count - 2, count - 1, count];
  return [1, '…', current - 1, current, current + 1, '…', count];
}
const pageList = computed(() => pages(browse.page, pageCount.value));
function setPage(p) {
  if (typeof p !== 'number' || p < 1 || p > pageCount.value || p === browse.page) return;
  browse.resultsStale = true;
  browse.page = p;
  document.querySelector('.main')?.scrollTo({ top: 0, behavior: 'smooth' });
}

const installLabel = computed(() => (browse.projectType === 'modpack' ? 'Создать инстанс' : browse.projectType === 'datapack' ? 'Выбрать мир' : 'Установить'));
function openProject(hit) {
  if (browse.resultsStale || browse.resultsSource !== browse.source || browse.resultsType !== browse.projectType) return;
  browse.openProjectId = hit.project_id;
  document.querySelector('.main')?.scrollTo({ top: 0 });
}
function unlockProvided(type) { browse.resultsStale = true; if (!browse.overridden.includes(type)) browse.overridden = [...browse.overridden, type]; browse.page = 1; }
function relockAll() { browse.resultsStale = true; browse.overridden = []; browse.page = 1; }
function clearAll() { browse.resultsStale = true; clearFilters(); browse.hideInstalled = false; }
function clearQuery() { browse.resultsStale = true; browse.query = ''; searchInput.value?.focus(); }
function cycleDisplay() { browse.displayMode = browse.displayMode === 'list' ? 'grid' : 'list'; savePrefs(); }
function setSort(value) { browse.resultsStale = true; browse.sort = value; browse.page = 1; }
function setPerPage(value) { browse.resultsStale = true; browse.perPage = value; browse.page = 1; }

let queryTimer = 0;
watch(() => browse.query, () => {
  browse.resultsStale = true;
  clearTimeout(queryTimer);
  // Minecraft Inside режет частые запросы: для него ждём, пока пользователь
  // допишет запрос, а не дёргаем поиск на каждый промежуточный вариант.
  const delay = browse.source === 'minecraft-inside' ? 900 : browse.source === 'modrinth' ? 280 : 600;
  queryTimer = setTimeout(() => { if (browse.page !== 1) browse.page = 1; else runSearch(); }, delay);
});
watch([newFilters, () => browse.sort, () => browse.perPage, () => browse.page, () => browse.source, () => browse.projectType, () => browse.hideInstalled], () => runSearch());
watch(() => [browse.sort, browse.perPage], savePrefs);
watch(() => targetInstance.value?.id, async (id, previousId) => {
  if (!previousId || id === previousId) { refreshInstalled(); return; }
  browse.resultsStale = true;
  await refreshInstalled();
  if (targetInstance.value?.id !== id) return;
  if (browse.page !== 1) browse.page = 1;
  else runSearch();
});

function onKey(e) {
  if (browse.openProjectId) {
    if (e.key === 'Escape' && !document.querySelector('.xd-dialog-backdrop')) browse.openProjectId = '';
    return;
  }
  if ((e.ctrlKey && e.key.toLowerCase() === 'k') || (e.key === '/' && !['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName))) {
    e.preventDefault();
    searchInput.value?.focus();
  }
}

onMounted(async () => {
  window.addEventListener('keydown', onKey);
  loadTags();
  await refreshInstalled();
  runSearch();
});
onUnmounted(() => { window.removeEventListener('keydown', onKey); clearTimeout(queryTimer); browse.filtersOpen = false; });
</script>

<template>
  <div class="browse">
    <div class="browse-install-header" v-if="state.instances.length">
      <template v-if="browse.projectType === 'modpack'">
        <span class="bih-icon bih-new"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg></span>
        <div class="bih-text"><strong>Модпак ставится как новый инстанс</strong><span>Версия игры и загрузчик берутся из сборки</span></div>
      </template>
      <template v-else-if="targetInstance">
        <InstanceIcon :icon="targetInstance.icon" :size="40" />
        <div class="bih-text">
          <span>Установка в</span>
          <strong>{{ stripMinecraftFormatting(targetInstance.name) }}</strong>
        </div>
        <span class="bih-meta">{{ targetInstance.loader }} {{ targetInstance.mc_version }}</span>
        <XdSelect
          class="bih-switch"
          title="Сменить инстанс"
          trigger-label="Сменить"
          aria-label="Сменить инстанс"
          :menu-min-width="320"
          :model-value="targetInstance.id"
          :options="instanceOptions"
          @update:model-value="browse.instanceId = $event"
        />
      </template>
    </div>

    <ProjectPage v-if="browse.openProjectId" :key="browse.openProjectId" />

    <template v-else>
      <nav class="browse-tabs browse-source-tabs" aria-label="Источник каталога">
        <button
          v-for="s in SOURCES" :key="s.id" type="button"
          :class="{ active: browse.source === s.id }"
          :aria-current="browse.source === s.id ? 'page' : undefined"
          @click="setSource(s.id)"
        >{{ s.label }}</button>
      </nav>

      <nav class="browse-tabs" aria-label="Тип контента">
        <button
          v-for="t in PROJECT_TYPES" :key="t.id" type="button"
          :class="{ active: browse.projectType === t.id }"
          :aria-current="browse.projectType === t.id ? 'page' : undefined"
          :disabled="!sourceSupportsType(t.id)"
          :title="sourceSupportsType(t.id) ? '' : `На ${sourceLabel(browse.source)} этого раздела нет`"
          @click="setProjectType(t.id)"
        >{{ t.label }}</button>
      </nav>

      <div class="browse-search">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
        <input ref="searchInput" v-model="browse.query" type="text" autocomplete="off" spellcheck="false" aria-label="Поиск в каталоге" :placeholder="`Искать среди ${typeInfo.sentence} на ${sourceLabel(browse.source)}…`" />
        <button v-if="browse.query" class="browse-search-clear" type="button" aria-label="Очистить" @click="clearQuery"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
      </div>

      <div class="browse-controls">
        <XdSelect
          class="browse-sort"
          prefix="Сортировка:"
          aria-label="Сортировка"
          :menu-min-width="240"
          :model-value="browse.sort"
          :options="sortOptions"
          @update:model-value="setSort"
        />
        <XdSelect
          class="browse-per-page"
          prefix="Показывать:"
          aria-label="Показывать на странице"
          :menu-min-width="170"
          :model-value="browse.perPage"
          :options="perPageOptions"
          @update:model-value="setPerPage"
        />
        <button class="browse-btn browse-filters-btn" type="button" @click="browse.filtersOpen = true">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5h18M6 12h12M10 19h4" /></svg>
          Фильтры
        </button>
        <button class="browse-icon-btn" type="button" :title="browse.displayMode === 'list' ? 'Сеткой' : 'Списком'" :aria-label="browse.displayMode === 'list' ? 'Показать сеткой' : 'Показать списком'" @click="cycleDisplay">
          <svg v-if="browse.displayMode === 'list'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1.5" /><rect x="14" y="3" width="7" height="7" rx="1.5" /><rect x="3" y="14" width="7" height="7" rx="1.5" /><rect x="14" y="14" width="7" height="7" rx="1.5" /></svg>
          <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01" /></svg>
        </button>
        <nav class="browse-pagination" v-if="pageCount > 1" aria-label="Страницы">
          <button type="button" class="pg-arrow" :disabled="browse.page <= 1" aria-label="Назад" @click="setPage(browse.page - 1)">‹</button>
          <template v-for="(p, i) in pageList" :key="`${p}-${i}`">
            <span v-if="p === '…'" class="pg-gap">…</span>
            <button v-else type="button" :class="{ active: p === browse.page }" :aria-current="p === browse.page ? 'page' : undefined" @click="setPage(p)">{{ p }}</button>
          </template>
          <button type="button" class="pg-arrow" :disabled="browse.page >= pageCount" aria-label="Вперёд" @click="setPage(browse.page + 1)">›</button>
        </nav>
      </div>

      <div class="browse-chips" v-if="userChips.length || providedChips.length || browse.overridden.length || browse.hideInstalled">
        <button v-for="c in providedChips" :key="`p-${c.type}`" type="button" class="browse-chip locked" :title="`Из инстанса «${stripMinecraftFormatting(targetInstance?.name)}». Нажми, чтобы снять`" @click="unlockProvided(c.type)">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></svg>
          {{ stripMinecraftFormatting(c.label) }}
        </button>
        <button v-for="c in userChips" :key="`u-${c.type}-${c.option}`" type="button" class="browse-chip" :class="{ negative: c.negative }" @click="setFilter(c.type, c.option, 'none')">
          {{ c.negative ? 'Без: ' : '' }}{{ stripMinecraftFormatting(c.label) }} <span aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></span>
        </button>
        <button v-if="browse.hideInstalled" type="button" class="browse-chip" @click="browse.hideInstalled = false">Скрыты установленные <span aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></span></button>
        <button v-if="browse.overridden.length" type="button" class="browse-chip ghost" @click="relockAll">Вернуть фильтры инстанса</button>
        <button v-if="userChips.length || browse.hideInstalled" type="button" class="browse-chip ghost" @click="clearAll">Сбросить всё</button>
      </div>

      <div class="browse-warn" v-if="browse.error && browse.hits.length">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z" /><path d="M12 9v4M12 17h.01" /></svg>
        <span>{{ stripMinecraftFormatting(browse.error) }}</span>
        <button class="browse-btn small" type="button" @click="runSearch()">Повторить</button>
      </div>

      <div class="browse-warn" v-if="browse.searchWarning"><span>{{ stripMinecraftFormatting(browse.searchWarning) }}</span></div>

      <section class="browse-results">
        <div v-if="browse.loading && !browse.hits.length" class="browse-loading">
          <div class="pc-skeleton" v-for="n in 4" :key="n"></div>
        </div>
        <div v-else-if="browse.error" class="browse-empty">
          <strong>Не удалось связаться с {{ sourceLabel(browse.source) }}</strong>
          <span>{{ stripMinecraftFormatting(browse.error) }}</span>
          <button class="browse-btn" type="button" @click="runSearch">Повторить</button>
        </div>
        <div v-else-if="!browse.hits.length" class="browse-empty">
          <strong>Ничего не найдено</strong>
          <span>Попробуй другой запрос или сними часть фильтров.</span>
        </div>
        <div v-else class="pc-list-wrap" :class="[`pc-layout-${browse.displayMode}`, { 'is-loading': browse.loading }]">
          <ProjectCard
            v-for="hit in browse.hits"
            :key="`${browse.resultsSource}-${browse.resultsType}-${hit.project_id}`"
            :hit="hit"
            :layout="browse.displayMode"
            :installed="isInstalled(hit.project_id)"
            :installing="browse.resultsStale || isInstalling(hit.project_id)"
            :install-label="installLabel"
            @open="openProject"
            @install="quickInstall"
          />
        </div>
        <nav class="browse-pagination bottom" v-if="pageCount > 1 && browse.hits.length" aria-label="Страницы">
          <button type="button" class="pg-arrow" :disabled="browse.page <= 1" aria-label="Назад" @click="setPage(browse.page - 1)">‹</button>
          <template v-for="(p, i) in pageList" :key="`b-${p}-${i}`">
            <span v-if="p === '…'" class="pg-gap">…</span>
            <button v-else type="button" :class="{ active: p === browse.page }" :aria-current="p === browse.page ? 'page' : undefined" @click="setPage(p)">{{ p }}</button>
          </template>
          <button type="button" class="pg-arrow" :disabled="browse.page >= pageCount" aria-label="Вперёд" @click="setPage(browse.page + 1)">›</button>
        </nav>
      </section>
    </template>

    <Transition name="browse-toast">
      <div v-if="browse.notice" class="browse-toast" :class="browse.notice.kind" role="status">
        <span>{{ stripMinecraftFormatting(browse.notice.text) }}</span>
        <button type="button" aria-label="Закрыть" @click="browse.notice = null"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
      </div>
    </Transition>
  </div>
</template>
