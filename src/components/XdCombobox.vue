<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, useId, watch } from 'vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

defineOptions({ inheritAttrs: false });

const props = defineProps({
  modelValue: { type: String, default: '' },
  options: { type: Array, default: () => [] },
  placeholder: { type: String, default: '' },
  ariaLabel: { type: String, default: 'Выбрать или ввести' },
  menuMinWidth: { type: Number, default: 240 },
  disabled: { type: Boolean, default: false },
});
const emit = defineEmits(['update:modelValue']);

const open = ref(false);
const showAll = ref(true);
const rootRef = ref(null);
const inputRef = ref(null);
const menuRef = ref(null);
const position = ref({ left: 0, top: 0, width: 240 });
const menuId = useId();

const normalizedOptions = computed(() => (Array.isArray(props.options) ? props.options : []).map((option) => {
  if (option && typeof option === 'object') {
    return { value: String(option.value ?? ''), label: stripMinecraftFormatting(option.label ?? option.value ?? '') };
  }
  return { value: String(option ?? ''), label: stripMinecraftFormatting(option ?? '') };
}));
const filteredOptions = computed(() => {
  const query = String(props.modelValue || '').trim().toLowerCase();
  const list = showAll.value || !query
    ? normalizedOptions.value
    : normalizedOptions.value.filter((option) => option.label.toLowerCase().includes(query) || option.value.toLowerCase().includes(query));
  return list.slice(0, 200);
});
const menuStyle = computed(() => ({
  left: `${position.value.left}px`,
  top: `${position.value.top}px`,
  width: `${position.value.width}px`,
}));

function isSelected(option) {
  return option.value === String(props.modelValue || '');
}

async function place() {
  await nextTick();
  const root = rootRef.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  const margin = 8;
  const width = Math.min(Math.max(rect.width, props.menuMinWidth), window.innerWidth - margin * 2);
  const height = menuRef.value?.offsetHeight || 180;
  let left = rect.left;
  let top = rect.bottom + 6;
  if (left + width + margin > window.innerWidth) left = Math.max(margin, window.innerWidth - width - margin);
  if (top + height + margin > window.innerHeight && rect.top - height - 6 >= margin) top = rect.top - height - 6;
  position.value = { left, top, width };
}

async function openMenu(all = true) {
  if (props.disabled) return;
  showAll.value = all;
  const rect = rootRef.value?.getBoundingClientRect();
  if (rect) {
    position.value = {
      left: rect.left,
      top: rect.bottom + 6,
      width: Math.max(rect.width, props.menuMinWidth),
    };
  }
  open.value = true;
  await place();
}

function close() {
  open.value = false;
}

async function toggle() {
  if (props.disabled) return;
  if (open.value) close();
  else await openMenu(true);
  inputRef.value?.focus();
}

function onInput(event) {
  emit('update:modelValue', event.target.value);
  showAll.value = false;
  if (!open.value) openMenu(false);
  else place();
}

function onInputClick() {
  if (!open.value) openMenu(true);
}

function choose(option) {
  emit('update:modelValue', option.value);
  close();
  nextTick(() => inputRef.value?.focus());
}

async function onInputKeydown(event) {
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    if (!open.value) await openMenu(true);
    await nextTick();
    const items = [...(menuRef.value?.querySelectorAll('.xd-select-item') || [])];
    const active = menuRef.value?.querySelector('[aria-selected="true"]');
    (active || (event.key === 'ArrowUp' ? items[items.length - 1] : items[0]))?.focus();
  } else if (event.key === 'Escape' && open.value) {
    event.preventDefault();
    close();
  } else if (event.key === 'Tab' && open.value) {
    close();
  }
}
function onFocusOut(event) {
  if (!open.value) return;
  const next = event.relatedTarget;
  if (next && (rootRef.value?.contains(next) || menuRef.value?.contains(next))) return;
  close();
}

function onMenuKeydown(event) {
  const items = [...(menuRef.value?.querySelectorAll('.xd-select-item') || [])];
  const current = items.indexOf(document.activeElement);
  if (event.key === 'Escape') {
    event.preventDefault();
    close();
    inputRef.value?.focus();
  } else if (event.key === 'Tab') {
    close();
  } else if (event.key === 'ArrowDown') {
    event.preventDefault();
    items[Math.min(items.length - 1, current + 1)]?.focus();
  } else if (event.key === 'ArrowUp') {
    event.preventDefault();
    if (current <= 0) inputRef.value?.focus();
    else items[current - 1]?.focus();
  } else if (event.key === 'Home') {
    event.preventDefault();
    items[0]?.focus();
  } else if (event.key === 'End') {
    event.preventDefault();
    items[items.length - 1]?.focus();
  }
}

function onPointerDown(event) {
  if (!open.value) return;
  if (rootRef.value?.contains(event.target) || menuRef.value?.contains(event.target)) return;
  close();
}

function onScroll(event) {
  if (!open.value) return;
  if (event.target instanceof Node && menuRef.value?.contains(event.target)) return;
  close();
}

function onResize() { close(); }
function onBlur() { close(); }
watch(() => props.disabled, (disabled) => { if (disabled) close(); });

onMounted(() => {
  window.addEventListener('pointerdown', onPointerDown, true);
  window.addEventListener('scroll', onScroll, true);
  window.addEventListener('resize', onResize);
  window.addEventListener('blur', onBlur);
});
onUnmounted(() => {
  window.removeEventListener('pointerdown', onPointerDown, true);
  window.removeEventListener('scroll', onScroll, true);
  window.removeEventListener('resize', onResize);
  window.removeEventListener('blur', onBlur);
});
</script>

<template>
  <div ref="rootRef" v-bind="$attrs" class="xd-combobox" :class="{ open }" @focusout="onFocusOut">
    <input
      ref="inputRef"
      type="text"
      :value="stripMinecraftFormatting(modelValue)"
      :placeholder="stripMinecraftFormatting(placeholder)"
      :disabled="disabled"
      :aria-label="ariaLabel"
      role="combobox"
      aria-autocomplete="list"
      aria-haspopup="listbox"
      :aria-controls="menuId"
      :aria-expanded="open"
      autocomplete="off"
      spellcheck="false"
      @input="onInput"
      @click="onInputClick"
      @keydown="onInputKeydown"
    />
    <button
      class="xd-combobox-toggle"
      type="button"
      tabindex="-1"
      :disabled="disabled"
      aria-label="Показать варианты"
      @mousedown.prevent
      @click.stop="toggle"
    >
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
    </button>
  </div>

  <Teleport to="body">
    <Transition name="xd-ctx">
      <div
        v-if="open"
        :id="menuId"
        ref="menuRef"
        class="xd-context-menu xd-select-menu xd-combobox-menu"
        :style="menuStyle"
        role="listbox"
        :aria-label="ariaLabel"
        @contextmenu.prevent
        @keydown="onMenuKeydown"
        @focusout="onFocusOut"
      >
        <button
          v-for="option in filteredOptions"
          :key="option.value + '|' + option.label"
          class="xd-context-item xd-select-item"
          :class="{ active: isSelected(option) }"
          type="button"
          role="option"
          :aria-selected="isSelected(option)"
          @mousedown.prevent
          @click="choose(option)"
        >
          <span class="xd-context-icon" aria-hidden="true">
            <svg v-if="isSelected(option)" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
          </span>
          <span class="xd-context-label">{{ stripMinecraftFormatting(option.label) }}</span>
        </button>
        <div v-if="!filteredOptions.length" class="xd-combobox-empty">Ничего не найдено</div>
      </div>
    </Transition>
  </Teleport>
</template>
