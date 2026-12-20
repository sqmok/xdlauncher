<script setup>
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref, watch, watchEffect } from 'vue';
import { state, init, launch } from './api.js';
import InstanceIcon from './components/InstanceIcon.vue';
import AccountAvatar from './components/AccountAvatar.vue';
import { useLiquidIndicator } from './liquidIndicator.js';
import TabPlay from './components/TabPlay.vue';
import DialogHost from './components/DialogHost.vue';
import ContextMenu from './components/ContextMenu.vue';
import BrowseSidebar from './components/BrowseSidebar.vue';
import UpdateDialog from './components/UpdateDialog.vue';
import { startupCheck } from './updater.js';
import { browse } from './browseState.js';
import brandPhoto from './assets/xdlanchart.jpg';
import { confirmDialog } from './dialog.js';
import { stripMinecraftFormatting } from './minecraftText.js';
import { getCurrentWindow } from '@tauri-apps/api/window';

const TabAccounts = defineAsyncComponent(() => import('./components/TabAccounts.vue'));
const TabMods = defineAsyncComponent(() => import('./components/TabMods.vue'));
const TabSettings = defineAsyncComponent(() => import('./components/TabSettings.vue'));
const TabAbout = defineAsyncComponent(() => import('./components/TabAbout.vue'));
const TabDeveloper = defineAsyncComponent(() => import('./components/TabDeveloper.vue'));

const tab = ref('play');
const baseTabs = [
  { id: 'play', label: 'Главная', iconPath: 'M8 5v14l11-7z' },
  { id: 'mods', label: 'Каталог', iconPath: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M15.5 8.5l-2 5-5 2 2-5z' },
  { id: 'accounts', label: 'Аккаунты', iconPath: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8M4 21c1.5-4 4.5-6 8-6s6.5 2 8 6' },
  { id: 'settings', label: 'Настройки', iconPath: 'M4 7h9M17 7h3M4 17h3M11 17h9M13 4v6M7 14v6' },
  { id: 'about', label: 'О лаунчере', iconPath: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M12 11v5M12 8h.01' },
];
const tabs = computed(() => state.config?.developer_mode
  ? [...baseTabs.slice(0, 3), { id: 'developer', label: 'Разработчик', iconPath: 'M8 6l-6 6 6 6M16 6l6 6-6 6' }, ...baseTabs.slice(3)]
  : baseTabs);
const primaryTabs = computed(() => tabs.value.filter((t) => !['settings', 'about'].includes(t.id)));
const secondaryTabs = computed(() => tabs.value.filter((t) => ['settings', 'about'].includes(t.id)));
const currentTab = computed(() => tabs.value.find((t) => t.id === tab.value) || tabs.value[0]);
const sidebarRef = ref(null);
const { indicatorRef: sidebarIndicatorRef, indicatorStyle: sidebarIndicatorStyle } = useLiquidIndicator(sidebarRef, tab);
const customName = computed(() => stripMinecraftFormatting(state.config?.custom_name).trim() || 'xd launcher');
const customSubtitle = computed(() => stripMinecraftFormatting(state.config?.custom_subtitle).trim() || 'Minecraft launcher');
const heroTitle = computed(() => stripMinecraftFormatting(state.config?.hero_title).trim() || 'Твой Minecraft — в один клик');
const heroSubtitle = computed(() => stripMinecraftFormatting(state.config?.hero_subtitle).trim());
const layoutClasses = computed(() => { const c = state.config || {}; return { 'sidebar-right': c.sidebar_position === 'right', 'menu-icons': c.menu_style === 'icons', 'menu-text': c.menu_style === 'text', compact: c.compact_mode, 'headings-normal': c.uppercase_headings === false, 'headings-filled': c.outline_headings === false, 'card-glass': c.card_style === 'glass', 'card-flat': c.card_style === 'flat', 'card-outline': c.card_style === 'outline', 'button-outline': c.button_style === 'outline', 'button-ghost': c.button_style === 'ghost', 'dev-mode': c.developer_mode }; });

function hexToRgb(hex, fallback) {
  const match = /^#([0-9a-f]{6})$/i.exec(hex || '');
  if (!match) return fallback;
  const value = parseInt(match[1], 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}
const bodyFonts = { unbounded: "'Unbounded','Segoe UI Variable','Segoe UI',system-ui,sans-serif", segoe: "Inter,'Segoe UI Variable','Segoe UI',system-ui,sans-serif", arial: "Arial,'Segoe UI',sans-serif", verdana: "Verdana,'Segoe UI',sans-serif", georgia: "Georgia,'Times New Roman',serif", consolas: "Consolas,'Cascadia Code',monospace", comic: "'Comic Sans MS','Segoe UI',sans-serif" };
const headingFonts = { unbounded: "'Unbounded','Segoe UI Variable Display','Segoe UI',sans-serif", 'arial-black': "'Arial Black','Segoe UI Variable Display','Segoe UI',sans-serif", segoe: "'Segoe UI Variable Display','Segoe UI',sans-serif", impact: "Impact,'Arial Black',sans-serif", georgia: "Georgia,'Times New Roman',serif", consolas: "Consolas,'Cascadia Code',monospace", verdana: "Verdana,'Segoe UI',sans-serif" };

let loadedCustomFontData = '__unset__';
let loadedCustomFontMatch = null;
let loadedCustomCss = '__unset__';

watchEffect(() => {
  const cfg = state.config;
  if (!cfg) return;
  const root = document.documentElement;
  const set = (key, value) => root.style.setProperty(key, String(value));
  const accentRgb = hexToRgb(cfg.accent, [255, 77, 0]);
  const accent2Rgb = hexToRgb(cfg.accent_2, [255, 122, 51]);
  const textRgb = hexToRgb(cfg.text_color, [245, 236, 220]);
  const panelRgb = hexToRgb(cfg.panel_color, [32, 21, 17]);
  const bgRgb = hexToRgb(cfg.background, [20, 15, 12]);
  const dangerRgb = hexToRgb(cfg.danger_color, [255, 90, 60]);
  const luminance = (0.2126 * accentRgb[0] + 0.7152 * accentRgb[1] + 0.0722 * accentRgb[2]) / 255;
  const onAccent = luminance > 0.35 ? '#06130b' : '#ffffff';
  root.dataset.theme = cfg.theme || 'varim';
  root.dataset.animations = cfg.animations_enabled === false ? 'off' : 'on';
  root.dataset.unlimitedFps = cfg.developer_mode && cfg.dev_show_fps && !cfg.dev_vsync ? 'on' : 'off';
  root.dataset.vsync = cfg.dev_vsync ? 'on' : 'off';
  root.dataset.antiFreeze = cfg.dev_anti_freeze ? 'on' : 'off';
  root.dataset.lowMemory = cfg.dev_low_memory ? 'on' : 'off';
  root.style.colorScheme = cfg.theme === 'light' ? 'light' : 'dark';
  set('--bg', cfg.background); set('--bg-2', cfg.background_mode === 'solid' ? cfg.background : cfg.bg_color_2);
  set('--text', cfg.text_color); set('--muted', cfg.muted_color); set('--muted-2', cfg.muted_color);
  set('--accent', cfg.accent); set('--accent-2', cfg.accent_2); set('--cyan', cfg.success_color); set('--ok', cfg.success_color); set('--danger', cfg.danger_color);
  set('--panel-solid', cfg.panel_color); set('--panel-solid-2', cfg.panel_color);
  set('--accent-rgb', accentRgb.join(',')); set('--accent2-rgb', accent2Rgb.join(',')); set('--text-rgb', textRgb.join(',')); set('--panel-rgb', panelRgb.join(',')); set('--bg-rgb', bgRgb.join(',')); set('--danger-rgb', dangerRgb.join(','));
  set('--border', `rgba(${accent2Rgb.join(',')},.24)`); set('--border-strong', `rgba(${accent2Rgb.join(',')},.48)`);
  set('--on-accent', onAccent);
  const customFontData = typeof cfg.custom_font_data === 'string' ? cfg.custom_font_data : '';
  const customFontChanged = loadedCustomFontData !== customFontData;
  if (customFontChanged) {
    loadedCustomFontData = customFontData;
    loadedCustomFontMatch = /^data:font\/(ttf|otf|woff2?);base64,[A-Za-z0-9+/=]+$/.exec(customFontData);
  }
  const customFontMatch = loadedCustomFontMatch;
  const bodyFont = bodyFonts[cfg.font_family] || bodyFonts.unbounded;
  const headingFont = headingFonts[cfg.heading_font] || headingFonts.unbounded;
  set('--font-body', cfg.font_family === 'custom' && customFontMatch ? `'XD Custom Font',${bodyFonts.segoe}` : bodyFont);
  set('--font-heading', cfg.heading_font === 'custom' && customFontMatch ? `'XD Custom Font',${headingFonts.segoe}` : headingFont);
  set('--custom-radius', `${cfg.corner_radius}px`); set('--custom-border-width', `${cfg.border_width}px`);
  set('--card-alpha', cfg.card_opacity / 100); set('--custom-blur', `${cfg.blur_amount}px`); set('--shadow-alpha', cfg.shadow_strength / 100);
  set('--grid-opacity', cfg.grid_opacity / 100); set('--glow-opacity', cfg.glow_strength / 100); set('--gradient-angle', `${cfg.gradient_angle}deg`);
  set('--bg-dim', cfg.background_dim / 100); set('--bg-blur', `${cfg.background_blur}px`); set('--bg-fit', cfg.background_fit || 'cover');
  set('--ui-scale', cfg.ui_scale / 100); set('--heading-scale', cfg.heading_scale / 100);
  set('--heading-letter-spacing', `calc(-0.045em + ${cfg.letter_spacing / 100}em)`); set('--anim-factor', Math.max(0.1, cfg.animation_speed / 100)); set('--liquid-factor', Math.min(2, Math.max(0.1, (cfg.liquid_speed ?? 100) / 100)));
  const image = cfg.background_mode === 'image' && /^(https?:\/\/|data:image\/)/i.test(cfg.background_image || '') && !cfg.background_image.includes('"') && !cfg.background_image.includes('\\') ? cfg.background_image : '';
  set('--custom-bg-image', image ? `url("${image}")` : 'none');
  let fontStyle = document.getElementById('xd-custom-font');
  if (!fontStyle) { fontStyle = document.createElement('style'); fontStyle.id = 'xd-custom-font'; document.head.appendChild(fontStyle); }
  if (customFontChanged) {
    const formats = { ttf: 'truetype', otf: 'opentype', woff: 'woff', woff2: 'woff2' };
    fontStyle.textContent = customFontMatch ? `@font-face{font-family:'XD Custom Font';src:url("${customFontData}") format("${formats[customFontMatch[1]]}");font-display:swap;}` : '';
  }
  let style = document.getElementById('xd-custom-css');
  if (!style) { style = document.createElement('style'); style.id = 'xd-custom-css'; document.head.appendChild(style); }
  const customCss = cfg.developer_mode && cfg.custom_css_enabled ? cfg.custom_css || '' : '';
  if (loadedCustomCss !== customCss) {
    loadedCustomCss = customCss;
    style.textContent = customCss;
  }
});

watch(() => state.config?.developer_mode, (enabled) => { if (!enabled && tab.value === 'developer') tab.value = 'settings'; });
watch(() => state.requestedTab, (requested) => { if (requested) { tab.value = requested; state.requestedTab = ''; } });
watch(tab, (value) => { if (value !== 'play') state.instancePageOpen = false; });
const fps = ref(0);
let fpsFrame = 0;
watchEffect((onCleanup) => {
  if (!state.config?.developer_mode || !state.config?.dev_show_fps) { fps.value = 0; return; }
  let frames = 0; let last = performance.now();
  const tick = (now) => { if (now - last > 1000) { frames = 0; last = now; } frames += 1; if (now - last >= 500) { fps.value = Math.round((frames * 1000) / (now - last)); frames = 0; last = now; } fpsFrame = requestAnimationFrame(tick); };
  fpsFrame = requestAnimationFrame(tick);
  onCleanup(() => cancelAnimationFrame(fpsFrame));
});
onUnmounted(() => cancelAnimationFrame(fpsFrame));
const selectedAccount = computed(() => {
  const cfg = state.config;
  if (!cfg || !cfg.accounts.length) return null;
  return cfg.accounts[Math.min(Math.max(cfg.selected_account, 0), cfg.accounts.length - 1)];
});
const selectedInstance = computed(() => state.instances.find((i) => i.id === state.config?.selected_instance) || state.instances[0] || null);
function createInstance() { state.showCreateInstance = true; tab.value = 'play'; }
async function playSelectedInstance() {
  if (!selectedInstance.value || state.busy) return;
  await launch(selectedInstance.value.mc_version, selectedInstance.value.loader, selectedInstance.value.id);
}
function formatPlaytime(seconds) {
  if (!seconds) return '0 мин';
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return hours ? `${hours} ч ${minutes} мин` : `${minutes} мин`;
}
function formatLastPlayed(seconds) {
  const value = Number(seconds);
  if (!Number.isFinite(value) || value <= 0) return 'ещё не запускался';
  const date = new Date(value * 1000);
  if (Number.isNaN(date.getTime())) return 'ещё не запускался';
  return date.toLocaleDateString('ru-RU', { day: 'numeric', month: 'long', year: 'numeric' });
}
const progressPercent = computed(() => {
  const p = state.progress;
  if (!Number.isFinite(p.value) || !Number.isFinite(p.maximum) || p.value < 0 || p.maximum <= 0) return 0;
  return Math.min(100, Math.round((p.value / p.maximum) * 100));
});
const progressWidth = computed(() => `${progressPercent.value}%`);
const menuScale = computed(() => {
  const size = Number(state.config?.menu_size) || 100;
  return Math.min(200, Math.max(10, size)) / 100;
});

const isMaximized = ref(false);

function currentWindow() {
  try { return getCurrentWindow(); } catch { return null; }
}
async function syncMaximized() {
  const w = currentWindow();
  if (w) isMaximized.value = await w.isMaximized().catch(() => false);
}
async function minimizeWindow() { await currentWindow()?.minimize().catch(() => {}); }
async function toggleMaximize() {
  await currentWindow()?.toggleMaximize().catch(() => {});
  await syncMaximized();
}
async function closeWindow() {
  if (state.config?.dev_confirm_close && !(await confirmDialog('Закрыть xd launcher?', { title: 'Закрыть лаунчер', confirmText: 'Закрыть', danger: true }))) return;
  await currentWindow()?.close().catch(() => {});
}

// Браузерные горячие клавиши WebView2 (обновление, печать, поиск, исходник, загрузки,
// история, навигация назад/вперёд) лаунчеру не нужны — гасим их.
function blockBrowserKeys(e) {
  const key = (e.key || '').toLowerCase();
  const ctrl = e.ctrlKey || e.metaKey;
  const devReload = state.config?.developer_mode && (key === 'f5' || (ctrl && key === 'r'));
  if (devReload) return;
  const blocked = key === 'f5' || key === 'f3' || key === 'f7' || key === 'browserback' || key === 'browserforward'
    || (e.altKey && (key === 'arrowleft' || key === 'arrowright' || key === 'home'))
    || (ctrl && ['r', 'p', 'f', 'g', 'u', 'j', 'h', 's', 'o', 'n', 't', 'w', 'd', 'e', 'l'].includes(key) && !(e.shiftKey && key === 'i'))
    || (ctrl && e.shiftKey && ['r', 'p', 'delete', 'o', 'b', 'a'].includes(key));
  if (blocked) e.preventDefault();
}
function blockMiddleClick(e) { if (e.button === 1) e.preventDefault(); }
function blockDrop(e) { if (!e.target.closest?.('[data-allow-drop]')) e.preventDefault(); }

let unlistenResize = null;
let appUnmounted = false;
onMounted(() => {
  window.addEventListener('keydown', blockBrowserKeys);
  window.addEventListener('auxclick', blockMiddleClick);
  window.addEventListener('mousedown', blockMiddleClick);
  window.addEventListener('dragover', blockDrop);
  window.addEventListener('drop', blockDrop);
  init().then(startupCheck);
  syncMaximized();
  currentWindow()?.onResized(syncMaximized).then((unlisten) => {
    if (appUnmounted) unlisten();
    else unlistenResize = unlisten;
  }).catch(() => {});
});
onUnmounted(() => {
  appUnmounted = true;
  window.removeEventListener('keydown', blockBrowserKeys);
  window.removeEventListener('auxclick', blockMiddleClick);
  window.removeEventListener('mousedown', blockMiddleClick);
  window.removeEventListener('dragover', blockDrop);
  window.removeEventListener('drop', blockDrop);
  unlistenResize?.();
  unlistenResize = null;
});
</script>

<template>
  <header class="titlebar" data-tauri-drag-region @dblclick="toggleMaximize">
    <div class="titlebar-brand" data-tauri-drag-region>
      <img class="titlebar-logo" :src="brandPhoto" alt="" data-tauri-drag-region />
      <span class="titlebar-name" data-tauri-drag-region>{{ customName }}</span>
      <span class="titlebar-breadcrumb" data-tauri-drag-region><span aria-hidden="true">›</span> {{ stripMinecraftFormatting(state.instancePageOpen && selectedInstance ? selectedInstance.name : currentTab.label) }}</span>
      <span class="dev-badge" data-tauri-drag-region v-if="state.config?.developer_mode">DEV</span>
    </div>
    <div class="window-controls" @dblclick.stop>
      <button type="button" aria-label="Свернуть" title="Свернуть" @click="minimizeWindow"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M5 12h14"/></svg></button>
      <button type="button" :aria-label="isMaximized ? 'Восстановить' : 'Развернуть'" :title="isMaximized ? 'Восстановить' : 'Развернуть'" @click="toggleMaximize"><svg v-if="isMaximized" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 9h10v10H9z"/><path d="M5 15V5h10"/></svg><svg v-else width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><rect x="6" y="6" width="12" height="12" rx="2"/></svg></button>
      <button type="button" class="window-close" aria-label="Закрыть" title="Закрыть" @click="closeWindow"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg></button>
    </div>
  </header>


  <div class="layout" v-if="state.config" :class="layoutClasses" :style="{ '--menu-scale': menuScale }">
    <aside class="sidebar" aria-label="Навигация" ref="sidebarRef">
      <div ref="sidebarIndicatorRef" class="liquid-indicator" :style="sidebarIndicatorStyle" aria-hidden="true"></div>
      <button
        v-for="t in primaryTabs"
        :key="t.id"
        type="button"
        :data-liquid-key="t.id"
        class="nav-btn"
        :class="{ active: tab === t.id }"
        :title="t.label"
        :aria-label="t.label"
        :aria-current="tab === t.id ? 'page' : undefined"
        @click="tab = t.id"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path :d="t.iconPath" />
        </svg>
        <span class="nav-text">{{ t.label }}</span>
      </button>
      <button class="nav-btn nav-create" type="button" title="Создать инстанс" aria-label="Создать инстанс" @click="createInstance">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
        <span class="nav-text">Создать инстанс</span>
      </button>
      <div class="sidebar-spacer"></div>
      <button
        v-for="t in secondaryTabs"
        :key="t.id"
        type="button"
        :data-liquid-key="t.id"
        class="nav-btn"
        :class="{ active: tab === t.id }"
        :title="t.label"
        :aria-label="t.label"
        :aria-current="tab === t.id ? 'page' : undefined"
        @click="tab = t.id"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path :d="t.iconPath" />
        </svg>
        <span class="nav-text">{{ t.label }}</span>
      </button>
      <button class="nav-btn account-nav" type="button" v-if="state.config.show_account_card" :title="stripMinecraftFormatting(selectedAccount?.username) || 'Аккаунты'" aria-label="Аккаунты" :aria-current="tab === 'accounts' ? 'page' : undefined" @click="tab = 'accounts'">
        <AccountAvatar class="avatar" :account="selectedAccount" />
        <span class="nav-text">{{ stripMinecraftFormatting(selectedAccount?.username) || 'Гость' }}</span>
      </button>
    </aside>

    <main class="main" :class="{ 'main-play': tab === 'play', 'main-browse': tab === 'mods' }" :key="tab">
      <div class="topbar">
        <div>
          <div class="topbar-eyebrow">{{ customName }}</div>
          <div class="topbar-title">{{ tab === 'play' && !state.instancePageOpen ? heroTitle : currentTab.label }}</div>
          <div class="topbar-subtitle" v-if="tab === 'play' && !state.instancePageOpen && heroSubtitle">{{ heroSubtitle }}</div>
          <div class="topbar-subtitle" v-else-if="state.config.show_titlebar_subtitle">{{ customSubtitle }}</div>
        </div>
        <div class="version-pill" v-if="state.launcherVersion && state.config.show_version_pill">v{{ state.launcherVersion }} <span class="beta-badge">Релиз</span></div>
      </div>

      <div class="global-error" role="alert" v-if="state.error">
        <span>{{ stripMinecraftFormatting(state.error) }}</span>
        <button type="button" aria-label="Закрыть сообщение об ошибке" @click="state.error = ''">×</button>
      </div>

      <TabPlay v-if="tab === 'play'" />
      <TabAccounts v-else-if="tab === 'accounts'" />
      <TabMods v-else-if="tab === 'mods'" />
      <TabSettings v-else-if="tab === 'settings'" />
      <TabDeveloper v-else-if="tab === 'developer' && state.config.developer_mode" />
      <TabAbout v-else />
    </main>

    <div class="browse-sidebar-backdrop" v-if="tab === 'mods' && browse.filtersOpen" @click="browse.filtersOpen = false"></div>
    <aside class="app-rightbar browse-rightbar" v-if="tab === 'mods'" :class="{ open: browse.filtersOpen }">
      <BrowseSidebar />
    </aside>
    <aside class="app-rightbar" v-else-if="state.config.show_account_card && !state.instancePageOpen">
      <section class="rightbar-section">
        <h3>Играть как</h3>
        <button class="rightbar-account" type="button" @click="tab = 'accounts'">
          <AccountAvatar class="avatar" :account="selectedAccount" />
          <span class="rightbar-account-meta">
            <strong>{{ stripMinecraftFormatting(selectedAccount?.username) || 'Гость' }}</strong>
            <span>{{ selectedAccount ? selectedAccount.type : 'аккаунт не выбран' }}</span>
          </span>
          <span aria-hidden="true">›</span>
        </button>
      </section>
      <section class="rightbar-section" v-if="selectedInstance">
        <h3>Выбранный инстанс</h3>
        <div class="rightbar-instance">
          <InstanceIcon :icon="selectedInstance.icon" :size="64" />
          <strong>{{ stripMinecraftFormatting(selectedInstance.name) }}</strong>
          <span>{{ selectedInstance.loader }} {{ selectedInstance.mc_version || '' }}</span>
          <span>Последний запуск: {{ formatLastPlayed(selectedInstance.last_played_at) }}</span>
          <span>Время игры: {{ formatPlaytime(selectedInstance.playtime_seconds) }}</span>
        </div>
        <button class="btn rightbar-launch" type="button" :disabled="state.busy || !selectedInstance.mc_version" @click="playSelectedInstance"><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13c0 .8.9 1.3 1.6.9l10-6.5c.6-.4.6-1.4 0-1.8l-10-6.5C8.9 4.2 8 4.7 8 5.5Z"/></svg>{{ state.runningInstanceId ? 'Запуск...' : state.busy ? 'Идёт операция...' : 'Играть' }}</button>
        <button class="btn secondary rightbar-action" type="button" @click="createInstance"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Новый инстанс</button>
      </section>
      <section class="rightbar-section" v-else>
        <h3>Инстансы</h3>
        <p class="rightbar-muted">Создай первый инстанс, чтобы начать играть.</p>
        <button class="btn rightbar-launch" type="button" @click="createInstance"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>Новый инстанс</button>
      </section>
      <section class="rightbar-section rightbar-status">
        <h3>Статус</h3>
        <p><span class="status-dot" :class="{ busy: state.busy }"></span>{{ stripMinecraftFormatting(state.progress.status) || 'готов' }}</p>
        <p class="rightbar-muted">{{ state.instances.length }} инстансов · {{ state.installedVersions.length }} версий<span v-if="state.launcherVersion"> · v{{ state.launcherVersion }} · Релиз</span></p>
      </section>
    </aside>
  </div>

  <div class="boot" v-else>
    <div class="boot-card">
      <div class="brand-mark"><img :src="brandPhoto" alt="xd launcher" /></div>
      <template v-if="state.bootError">
        <h1>Не удалось запустить лаунчер</h1>
        <p class="muted">Backend вернул ошибку при инициализации:</p>
        <pre class="log-panel" style="height: auto; max-height: 280px; margin-top: 14px">{{ stripMinecraftFormatting(state.bootError) }}</pre>
        <button class="btn" style="margin-top: 16px" @click="init">Повторить</button>
      </template>
      <template v-else>
        <h1>Загружаем лаунчер</h1>
        <p class="muted">Подтягиваем конфиг, аккаунты и установленные версии...</p>
        <div class="boot-progress"><div></div></div>
      </template>
    </div>
  </div>

  <div class="dev-overlay" v-if="state.config?.developer_mode && state.config?.dev_show_fps">FPS {{ fps }} · {{ state.config.dev_vsync ? 'анимации ограничены' : 'анимации без лимита' }} · {{ tab }} · v{{ state.launcherVersion || '—' }} Релиз · {{ state.busy ? 'busy' : 'idle' }}</div>

  <footer class="footer" v-if="!state.config || state.config.show_footer">
    <span class="status-dot" :class="{ busy: state.busy }"></span>
    <div class="progress-bar"><div :style="{ width: progressWidth }"></div></div>
    <span class="status">{{ stripMinecraftFormatting(state.progress.status) || 'готов' }}</span>
    <span class="progress-percent" v-if="state.progress.maximum > 0">{{ progressPercent }}%</span>
  </footer>

  <DialogHost />
  <ContextMenu />
  <UpdateDialog />
</template>
