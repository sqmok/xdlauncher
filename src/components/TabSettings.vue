<script setup>
import { computed, ref, watch } from 'vue';
import { state, api, customizationDefaults, queueSaveConfig, saveConfigPatch, trimLogs } from '../api.js';
import XdSelect from './XdSelect.vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

const saving = ref(false);
const togglingDeveloper = ref(false);
const saved = ref(false);
const error = ref('');
const longStringCache = [];
function longStringToken(item) {
  const cached = longStringCache.find(([value]) => value === item);
  if (cached) return cached[1];
  // Хэш по всей строке: изменение в середине custom CSS/шрифта/фона видно,
  // а кэш по той же строке не даёт пересчитывать мегабайты на каждый слайдер.
  let h1 = 2166136261;
  let h2 = 5381;
  for (let i = 0; i < item.length; i += 1) {
    const code = item.charCodeAt(i);
    h1 = Math.imul(h1 ^ code, 16777619);
    h2 = Math.imul(h2, 33) ^ code;
  }
  const token = `__long__:${item.length}:${(h1 >>> 0).toString(36)}:${(h2 >>> 0).toString(36)}`;
  longStringCache.unshift([item, token]);
  longStringCache.length = Math.min(longStringCache.length, 2);
  return token;
}
function configSnapshot(value = state.config) {
  return JSON.stringify(value, (_key, item) => (typeof item === 'string' && item.length > 1000 ? longStringToken(item) : item));
}
const savedSnapshot = ref(configSnapshot());
const dirty = computed(() => configSnapshot() !== savedSnapshot.value);
watch(dirty, (value) => { if (value) saved.value = false; });
watch(() => state.config?.dev_low_memory, (enabled) => { if (enabled) trimLogs(); });
const fontInput = ref(null);
const fontError = ref('');
const fontMessage = ref('');

const ramOptions = computed(() => {
  const total = Math.max(state.ramMb, 4096);
  const opts = [];
  for (let gb = 1; gb * 1024 <= total; gb *= 2) opts.push(gb * 1024);
  if (!opts.includes(4096)) opts.push(4096);
  if (state.config?.ram && !opts.includes(state.config.ram)) opts.push(state.config.ram);
  opts.sort((a, b) => a - b);
  return opts;
});
const ramSelectOptions = computed(() => ramOptions.value.map((value) => ({ value, label: `${value / 1024} ГБ` })));
const mirrorOptions = [
  { value: 'eu', label: 'Mojang (eu)' },
  { value: 'ru', label: 'BMCLAPI (ru, без VPN)' },
];
const gpuOptions = [
  { value: 'default', label: 'По умолчанию' },
  { value: 'discrete', label: 'Дискретный' },
  { value: 'integrated', label: 'Интегрированный' },
];

const presets = [
  { id: 'varim', label: 'Варим с утра', colors: { background: '#140f0c', bg_color_2: '#2a160d', panel_color: '#201511', text_color: '#f5ecdc', muted_color: '#cdb69e', accent: '#ff4d00', accent_2: '#ff7a33', danger_color: '#ff5a3c', success_color: '#ffb347' } },
  { id: 'midnight', label: 'Полночь', colors: { background: '#070812', bg_color_2: '#141735', panel_color: '#11142b', text_color: '#eef0ff', muted_color: '#aab2d5', accent: '#7c5cff', accent_2: '#22d3ee', danger_color: '#fb7185', success_color: '#34d399' } },
  { id: 'forest', label: 'Лес', colors: { background: '#07130d', bg_color_2: '#123524', panel_color: '#0e2418', text_color: '#eafff1', muted_color: '#a7c9b2', accent: '#22c55e', accent_2: '#a3e635', danger_color: '#fb7185', success_color: '#4ade80' } },
  { id: 'ocean', label: 'Океан', colors: { background: '#04141d', bg_color_2: '#07304a', panel_color: '#082638', text_color: '#e6f7ff', muted_color: '#9fc6d8', accent: '#0ea5e9', accent_2: '#22d3ee', danger_color: '#fb7185', success_color: '#2dd4bf' } },
  { id: 'candy', label: 'Конфета', colors: { background: '#1d0718', bg_color_2: '#3b0f35', panel_color: '#2b1027', text_color: '#fff0fb', muted_color: '#e3a9d6', accent: '#ec4899', accent_2: '#a855f7', danger_color: '#fb7185', success_color: '#facc15' } },
  { id: 'mono', label: 'Монохром', colors: { background: '#0a0a0a', bg_color_2: '#1c1c1c', panel_color: '#151515', text_color: '#f5f5f5', muted_color: '#bdbdbd', accent: '#ffffff', accent_2: '#a3a3a3', danger_color: '#ef4444', success_color: '#e5e5e5' } },
  { id: 'light', label: 'Светлая', colors: { background: '#f3eadc', bg_color_2: '#e7d7bd', panel_color: '#fff8ec', text_color: '#241610', muted_color: '#6f5847', accent: '#e63d00', accent_2: '#ff7a33', danger_color: '#d92d20', success_color: '#b45309' } },
  { id: 'custom', label: 'Своя тема', colors: null },
];
const colorFields = [
  { key: 'accent', label: 'Акцент' }, { key: 'accent_2', label: 'Второй акцент' }, { key: 'background', label: 'Фон' }, { key: 'bg_color_2', label: 'Фон градиента' },
  { key: 'panel_color', label: 'Панели' }, { key: 'text_color', label: 'Текст' }, { key: 'muted_color', label: 'Вторичный текст' }, { key: 'success_color', label: 'Успех' }, { key: 'danger_color', label: 'Ошибка' },
];
const backgroundSelects = [
  { key: 'background_mode', label: 'Режим фона', options: [['gradient', 'Градиент'], ['image', 'Картинка по URL'], ['solid', 'Сплошной цвет']] },
  { key: 'background_fit', label: 'Картинка фона', options: [['cover', 'Заполнить'], ['contain', 'Вписать'], ['auto', 'Оригинальный размер']] },
];
const backgroundSliders = [
  { key: 'gradient_angle', label: 'Угол градиента', min: 0, max: 360, unit: '°' }, { key: 'background_dim', label: 'Затемнение картинки', min: 0, max: 90, unit: '%' },
  { key: 'background_blur', label: 'Размытие картинки', min: 0, max: 30, unit: 'px' }, { key: 'grid_opacity', label: 'Сетка на фоне', min: 0, max: 100, unit: '%' },
  { key: 'glow_strength', label: 'Свечение фона', min: 0, max: 100, unit: '%' },
];
const typographySelects = computed(() => {
  const customOption = {
    value: 'custom',
    label: state.config?.custom_font_name ? `Свой: ${stripMinecraftFormatting(state.config.custom_font_name)}` : 'Свой шрифт',
    disabled: !state.config?.custom_font_data,
  };
  return [
    { key: 'font_family', label: 'Основной шрифт', options: [{ value: 'unbounded', label: 'Unbounded' }, { value: 'segoe', label: 'Segoe UI' }, { value: 'arial', label: 'Arial' }, { value: 'verdana', label: 'Verdana' }, { value: 'georgia', label: 'Georgia' }, { value: 'consolas', label: 'Consolas' }, { value: 'comic', label: 'Comic Sans' }, customOption] },
    { key: 'heading_font', label: 'Шрифт заголовков', options: [{ value: 'unbounded', label: 'Unbounded' }, { value: 'arial-black', label: 'Arial Black — широкий' }, { value: 'segoe', label: 'Segoe UI' }, { value: 'impact', label: 'Impact' }, { value: 'georgia', label: 'Georgia' }, { value: 'consolas', label: 'Consolas' }, { value: 'verdana', label: 'Verdana' }, customOption] },
  ];
});
const typographySliders = [
  { key: 'ui_scale', label: 'Масштаб контента', min: 50, max: 150, unit: '%' }, { key: 'heading_scale', label: 'Размер заголовков', min: 50, max: 180, unit: '%' },
  { key: 'letter_spacing', label: 'Межбуквенный интервал', min: -2, max: 12, unit: '' },
];
const surfaceSelects = [
  { key: 'card_style', label: 'Стиль карточек', options: [['solid', 'Плотные'], ['glass', 'Стекло'], ['flat', 'Плоские'], ['outline', 'Только контур']] },
  { key: 'button_style', label: 'Стиль кнопок', options: [['solid', 'Заливка'], ['outline', 'Контур'], ['ghost', 'Без рамки']] },
];
const surfaceSliders = [
  { key: 'corner_radius', label: 'Скругление углов', min: 0, max: 32, unit: 'px' }, { key: 'border_width', label: 'Толщина рамок', min: 0, max: 4, unit: 'px' },
  { key: 'card_opacity', label: 'Плотность карточек', min: 0, max: 100, unit: '%' }, { key: 'blur_amount', label: 'Blur карточек', min: 0, max: 30, unit: 'px' },
  { key: 'shadow_strength', label: 'Сила теней', min: 0, max: 100, unit: '%' }, { key: 'animation_speed', label: 'Скорость анимаций', min: 10, max: 300, unit: '%' },
  { key: 'liquid_speed', label: 'Скорость переползания', min: 10, max: 200, unit: '%' },
];
const layoutSelects = [
  { key: 'sidebar_position', label: 'Положение меню', options: [['left', 'Слева'], ['right', 'Справа']] },
  { key: 'menu_style', label: 'Вид меню', options: [['full', 'Иконки и текст'], ['icons', 'Только иконки'], ['text', 'Только текст']] },
];
const toggleFields = [
  { key: 'uppercase_headings', label: 'Заголовки капсом' }, { key: 'outline_headings', label: 'Контурные акценты в заголовках' },
  { key: 'compact_mode', label: 'Компактный интерфейс' }, { key: 'animations_enabled', label: 'Анимации интерфейса' },
  { key: 'show_account_card', label: 'Карточка аккаунта в меню' }, { key: 'show_footer', label: 'Нижняя строка статуса' },
  { key: 'show_titlebar_subtitle', label: 'Подпись в заголовке окна' }, { key: 'show_version_pill', label: 'Версия лаунчера сверху' },
];

function applyPreset(preset) { state.config.theme = preset.id; if (preset.colors) Object.assign(state.config, preset.colors); saved.value = false; }
function markCustom() { state.config.theme = 'custom'; saved.value = false; }
function resetCustomization() {
  const preserved = {};
  for (const key of ['developer_mode', 'custom_css', 'custom_css_enabled', 'dev_show_fps', 'dev_vsync', 'dev_anti_freeze', 'dev_low_memory', 'dev_verbose_logs', 'dev_confirm_close', 'discord_rpc', 'custom_font_selection_migrated']) preserved[key] = state.config[key];
  Object.assign(state.config, customizationDefaults, preserved);
  saved.value = false;
}
function isValidHex(value) { return /^#[0-9a-f]{6}$/i.test(String(value || '')); }
function isValidResolution(value, min, max) { return Number.isInteger(value) && value >= min && value <= max; }
function validateSettings() {
  for (const field of colorFields) {
    if (!isValidHex(state.config[field.key])) return `Проверь цвет «${field.label}»: нужен HEX в формате #RRGGBB.`;
    state.config[field.key] = String(state.config[field.key]).toLowerCase();
  }
  if (!isValidResolution(state.config.resolution_w, 320, 7680)) return 'Ширина окна должна быть целым числом от 320 до 7680.';
  if (!isValidResolution(state.config.resolution_h, 240, 4320)) return 'Высота окна должна быть целым числом от 240 до 4320.';
  return '';
}
const FONT_TYPES = { ttf: 'font/ttf', otf: 'font/otf', woff: 'font/woff', woff2: 'font/woff2' };
async function onCustomFontChange(event) {
  const file = event.target.files?.[0];
  event.target.value = '';
  if (!file) return;
  fontError.value = '';
  fontMessage.value = '';
  const extension = file.name.split('.').pop()?.toLowerCase();
  const mime = FONT_TYPES[extension];
  if (!mime) { fontError.value = 'Поддерживаются только TTF, OTF, WOFF и WOFF2.'; return; }
  if (file.size > 8 * 1024 * 1024) { fontError.value = 'Файл шрифта больше 8 МБ.'; return; }
  try {
    const buffer = await file.arrayBuffer();
    const checkFace = new FontFace('XD Custom Font Check', buffer);
    await checkFace.load();
    const bytes = new Uint8Array(buffer);
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    state.config.custom_font_name = file.name;
    state.config.custom_font_data = `data:${mime};base64,${btoa(binary)}`;
    state.config.font_family = 'custom';
    state.config.heading_font = 'custom';
    state.config.custom_font_selection_migrated = true;
    saved.value = false;
    fontMessage.value = 'Шрифт применён. Нажми «Сохранить настройки», чтобы он остался после перезапуска.';
  } catch {
    fontError.value = 'Не удалось прочитать шрифт. Проверь, что файл не повреждён.';
  }
}
function removeCustomFont() {
  state.config.custom_font_name = '';
  state.config.custom_font_data = '';
  if (state.config.font_family === 'custom') state.config.font_family = 'unbounded';
  if (state.config.heading_font === 'custom') state.config.heading_font = 'unbounded';
  state.config.custom_font_selection_migrated = true;
  saved.value = false;
  fontError.value = '';
  fontMessage.value = 'Свой шрифт убран. Нажми «Сохранить настройки», чтобы сохранить изменение.';
}
async function toggleDeveloper() {
  if (togglingDeveloper.value) return;
  togglingDeveloper.value = true;
  error.value = '';
  const previous = state.config.developer_mode;
  const next = !previous;
  state.config.developer_mode = next;
  try {
    await saveConfigPatch({ developer_mode: next });
    const baseline = JSON.parse(savedSnapshot.value);
    baseline.developer_mode = next;
    savedSnapshot.value = configSnapshot(baseline);
    saved.value = !dirty.value;
  } catch (e) {
    state.config.developer_mode = previous;
    error.value = String(e);
  } finally {
    togglingDeveloper.value = false;
  }
}

async function save() {
  if (saving.value || !dirty.value) return;
  error.value = validateSettings();
  if (error.value) return;
  const snapshot = configSnapshot();
  saving.value = true;
  saved.value = false;
  try {
    await queueSaveConfig();
    savedSnapshot.value = snapshot;
    saved.value = !dirty.value;
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}

async function openMcDir() {
  error.value = '';
  try {
    await api.openFolder(null);
  } catch (e) {
    error.value = String(e);
  }
}
</script>

<template>
  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Интерфейс</div>
        <h2>Размер меню</h2>
        <p class="card-subtitle">Масштаб бокового меню лаунчера, от 10% до 200%. Применяется сразу, сохраняется кнопкой ниже.</p>
      </div>
      <span class="pill">{{ state.config.menu_size }}%</span>
    </div>
    <div class="menu-size-row">
      <span>10%</span>
      <input type="range" min="10" max="200" step="1" v-model.number="state.config.menu_size" aria-label="Размер меню" />
      <span>200%</span>
      <button class="btn secondary menu-size-reset" type="button" @click="state.config.menu_size = 100">100%</button>
    </div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Кастомизация</div><h2>Темы</h2><p class='card-subtitle'>Пресет применяется сразу. После настройки нажми «Сохранить настройки» внизу.</p></div><span class='pill'>{{ state.config.theme }}</span></div>
    <div class='preset-grid'>
      <button v-for='preset in presets' :key='preset.id' type='button' class='preset-btn' :class='{ active: state.config.theme === preset.id }' :style='{ background: preset.colors ? `linear-gradient(135deg, ${preset.colors.background}, ${preset.colors.bg_color_2})` : undefined, borderColor: preset.colors?.accent, color: preset.colors?.text_color }' @click='applyPreset(preset)'>
        <span class='preset-swatches' v-if='preset.colors'><i :style='{ background: preset.colors.accent }'></i><i :style='{ background: preset.colors.accent_2 }'></i><i :style='{ background: preset.colors.text_color }'></i></span>
        <strong>{{ preset.label }}</strong>
      </button>
    </div>
    <div class='actions-row'><button class='btn secondary' type='button' @click='resetCustomization'>Сбросить кастомизацию</button></div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Цвета</div><h2>Палитра</h2><p class='card-subtitle'>Любой цвет можно выбрать пипеткой или ввести HEX вручную.</p></div></div>
    <div class='color-grid'>
      <label class='color-field' v-for='field in colorFields' :key='field.key'><span>{{ field.label }}</span><span class='color-inputs'><input type='color' v-model='state.config[field.key]' @input='markCustom' /><input type='text' v-model='state.config[field.key]' :aria-invalid='!isValidHex(state.config[field.key])' @input='markCustom' spellcheck='false' /></span></label>
    </div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Фон</div><h2>Фон и свечение</h2></div></div>
    <div class='form-grid'>
      <label class='field' v-for='field in backgroundSelects' :key='field.key'>{{ field.label }}<XdSelect class='xd-select-field' :aria-label='field.label' v-model='state.config[field.key]' :options='field.options.map(([value, label]) => ({ value, label }))' /></label>
      <label class='field' v-if="state.config.background_mode === 'image'">URL картинки фона<input type='text' v-model='state.config.background_image' placeholder='https://...' spellcheck='false' /></label>
    </div>
    <div class='custom-sliders'><div class='custom-slider' v-for='field in backgroundSliders' :key='field.key'><div class='custom-slider-head'><span>{{ field.label }}</span><strong>{{ state.config[field.key] }}{{ field.unit }}</strong></div><input type='range' :min='field.min' :max='field.max' step='1' v-model.number='state.config[field.key]' /></div></div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Типографика</div><h2>Шрифты и текст</h2></div></div>
    <div class='form-grid'><label class='field' v-for='field in typographySelects' :key='field.key'>{{ field.label }}<XdSelect class='xd-select-field' :aria-label='field.label' v-model='state.config[field.key]' :options='field.options' /></label></div>
    <div class='custom-font-panel'>
      <div>
        <strong>Свой шрифт</strong>
        <p>Загрузи TTF, OTF, WOFF или WOFF2 до 8 МБ. Он применится сразу ко всему лаунчеру и появится пунктом «Свой» в обоих списках выше; любой встроенный шрифт можно выбрать обратно.</p>
        <p class='custom-font-current' v-if='state.config.custom_font_name'>Сейчас установлен: {{ stripMinecraftFormatting(state.config.custom_font_name) }}</p>
        <p class='font-preview'>Съешь же ещё этих мягких французских булок, да выпей чаю. ABC abc 1234567890</p>
        <p class='ok-text' v-if='fontMessage'>{{ stripMinecraftFormatting(fontMessage) }}</p>
        <p class='error-text' v-if='fontError'>{{ stripMinecraftFormatting(fontError) }}</p>
      </div>
      <div class='custom-font-actions'>
        <input ref='fontInput' type='file' accept='.ttf,.otf,.woff,.woff2,font/ttf,font/otf,font/woff,font/woff2' @change='onCustomFontChange' />
        <button class='btn' type='button' @click='fontInput?.click()'>Выбрать шрифт</button>
        <button class='btn secondary' type='button' v-if='state.config.custom_font_data' @click='removeCustomFont'>Убрать свой шрифт</button>
      </div>
    </div>
    <div class='custom-sliders'><div class='custom-slider' v-for='field in typographySliders' :key='field.key'><div class='custom-slider-head'><span>{{ field.label }}</span><strong>{{ state.config[field.key] }}{{ field.unit }}</strong></div><input type='range' :min='field.min' :max='field.max' step='1' v-model.number='state.config[field.key]' /></div></div>
    <div class='form-grid' style='margin-top: 12px'>
      <label class='field'>Название лаунчера<input type='text' v-model='state.config.custom_name' maxlength='40' /></label>
      <label class='field'>Подпись лаунчера<input type='text' v-model='state.config.custom_subtitle' maxlength='60' /></label>
      <label class='field'>Заголовок на главном экране<input type='text' v-model='state.config.hero_title' maxlength='90' /></label>
      <label class='field'>Описание на главном экране<input type='text' v-model='state.config.hero_subtitle' maxlength='240' /></label>
    </div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Поверхности</div><h2>Карточки и кнопки</h2></div></div>
    <div class='form-grid'><label class='field' v-for='field in surfaceSelects' :key='field.key'>{{ field.label }}<XdSelect class='xd-select-field' :aria-label='field.label' v-model='state.config[field.key]' :options='field.options.map(([value, label]) => ({ value, label }))' /></label></div>
    <div class='custom-sliders'><div class='custom-slider' v-for='field in surfaceSliders' :key='field.key'><div class='custom-slider-head'><span>{{ field.label }}</span><strong>{{ state.config[field.key] }}{{ field.unit }}</strong></div><input type='range' :min='field.min' :max='field.max' step='1' v-model.number='state.config[field.key]' /></div></div>
  </section>

  <section class='card'>
    <div class='section-head'><div><div class='section-kicker'>Layout</div><h2>Расположение и элементы</h2></div></div>
    <div class='form-grid'><label class='field' v-for='field in layoutSelects' :key='field.key'>{{ field.label }}<XdSelect class='xd-select-field' :aria-label='field.label' v-model='state.config[field.key]' :options='field.options.map(([value, label]) => ({ value, label }))' /></label></div>
    <div class='toggle-list'><label class='switch toggle-row' v-for='field in toggleFields' :key='field.key'><input type='checkbox' v-model='state.config[field.key]' />{{ field.label }}</label></div>
  </section>

  <section class='card dev-toggle-card'>
    <div class='section-head'><div><div class='section-kicker'>Developer</div><h2>Режим разработчика</h2><p class='card-subtitle'>Открывает отдельную вкладку: диагностика, состояние лаунчера, логи, импорт/экспорт конфига без токенов, custom CSS, FPS-оверлей и быстрые папки. Переключение сохраняется сразу.</p></div><span class='pill'>{{ state.config.developer_mode ? 'включён' : 'выключен' }}</span></div>
    <button class='btn' :class='{ danger: state.config.developer_mode }' type='button' :disabled='togglingDeveloper' @click='toggleDeveloper'>{{ state.config.developer_mode ? 'Выключить режим разработчика' : 'Включить режим разработчика' }}</button>
    <p class='ok-text' v-if='state.config.developer_mode'>Вкладка «Разработчик» уже появилась в боковом меню.</p>
  </section>

  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Производительность</div>
        <h2>Память и запуск</h2>
        <p class="card-subtitle">Сколько оперативной памяти отдавать Minecraft.</p>
      </div>
      <span class="pill">Всего: {{ Math.round(state.ramMb / 1024) }} ГБ</span>
    </div>
    <div class="form-grid">
      <label class="field">
        ОЗУ для игры
        <XdSelect class="xd-select-field" aria-label="ОЗУ для игры" v-model="state.config.ram" :options="ramSelectOptions" />
      </label>
    </div>
    <div class="toggle-list">
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.optimized" />
        Оптимизированные GC-флаги (Aikar)
      </label>
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.dev_vsync" />
        Ограничивать декоративные анимации лаунчера (не настоящий VSync и не влияет на игру)
      </label>
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.dev_anti_freeze" />
        Режим против фризов интерфейса — меньше blur и бесконечных анимаций, реже обновления лога и прогресса
      </label>
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.dev_low_memory" />
        Экономный режим интерфейса — короче лог, меньше blur и анимаций; лог обрезается сразу
      </label>
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.console" />
        Отдельное окно консоли игры
      </label>
      <label class="switch toggle-row">
        <input type="checkbox" v-model="state.config.discord_rpc" />
        Discord Rich Presence — показывать в Discord лаунчер, инстанс, версию Minecraft и загрузчик
      </label>
    </div>
  </section>

  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Runtime</div>
        <h2>Java</h2>
        <p class="card-subtitle">Авто-установка подберёт подходящую версию Java сама.</p>
      </div>
    </div>
    <label class="switch toggle-row">
      <input type="checkbox" v-model="state.config.java_auto" />
      Авто-установка Java (Adoptium)
    </label>
    <div class="form-grid" style="margin-top: 12px">
      <label class="field">
        Путь к Java
        <input
          type="text"
          v-model="state.config.java_path"
          placeholder="…/bin/java"
          :disabled="state.config.java_auto"
        />
      </label>
      <label class="field">
        Доп. JVM-аргументы
        <input type="text" v-model="state.config.java_args" placeholder="-XX:+UseG1GC" />
      </label>
    </div>
  </section>

  <section class="card">
    <div class="section-head">
      <div>
        <div class="section-kicker">Игра</div>
        <h2>Окно и загрузки</h2>
      </div>
    </div>
    <div class="grid-2">
      <label class="field">
        Ширина окна
        <input type="text" inputmode="numeric" v-model.number="state.config.resolution_w" :aria-invalid="!isValidResolution(state.config.resolution_w, 320, 7680)" />
      </label>
      <label class="field">
        Высота окна
        <input type="text" inputmode="numeric" v-model.number="state.config.resolution_h" :aria-invalid="!isValidResolution(state.config.resolution_h, 240, 4320)" />
      </label>
    </div>
    <div class="form-grid" style="margin-top: 12px">
      <label class="field">
        Зеркало загрузок
        <XdSelect class="xd-select-field" aria-label="Зеркало загрузок" v-model="state.config.mirror" :options="mirrorOptions" />
      </label>
      <label class="field">
        GPU (Linux)
        <XdSelect class="xd-select-field" aria-label="GPU (Linux)" v-model="state.config.gpu" :options="gpuOptions" />
      </label>
    </div>
  </section>

  <section class="card">
    <div class="actions-row" style="margin-top: 0">
      <button class="btn" type="button" :disabled="saving || !dirty" @click="save">
        {{ saving ? 'Сохраняем...' : dirty ? 'Сохранить настройки' : 'Настройки сохранены' }}
      </button>
      <button class="btn secondary" type="button" @click="openMcDir">Открыть папку .xdlauncher</button>
    </div>
    <p class="card-subtitle" v-if="dirty && !saving">Есть несохранённые изменения.</p>
    <p class="ok-text" v-if="saved">Настройки сохранены.</p>
    <p class="error-text" v-if="error">{{ stripMinecraftFormatting(error) }}</p>
  </section>
</template>
