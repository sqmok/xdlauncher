<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, useId, watch } from 'vue';
import { stripMinecraftFormatting } from '../minecraftText.js';

defineOptions({ inheritAttrs: false });

const props = defineProps({
  modelValue: { type: [String, Number], default: '' },
  options: { type: Array, default: () => [] },
  prefix: { type: String, default: '' },
  triggerLabel: { type: String, default: '' },
  ariaLabel: { type: String, default: 'Выбрать' },
  menuMinWidth: { type: Number, default: 210 },
  disabled: { type: Boolean, default: false },
  placeholder: { type: String, default: '' },
});
const emit = defineEmits(['update:modelValue']);

const open = ref(false);
const triggerRef = ref(null);
const menuRef = ref(null);
const position = ref({ left: 0, top: 0, width: 210 });
const menuId = useId();
const normalizedOptions = computed(() => (Array.isArray(props.options) ? props.options : [])
  .filter((option) => option && typeof option === 'object')
  .map((option) => ({ ...option, label: option.label ?? option.value ?? '', disabled: !!option.disabled })));
const selected = computed(() => normalizedOptions.value.find((option) => String(option.value) === String(props.modelValue)) || null);
const selectedLabel = computed(() => stripMinecraftFormatting(props.triggerLabel || selected.value?.label || props.placeholder || String(props.modelValue ?? '')));
const menuStyle = computed(() => ({
  left: `${position.value.left}px`,
  top: `${position.value.top}px`,
  width: `${position.value.width}px`,
}));

function isSelected(option) {
  return String(option.value) === String(props.modelValue);
}

async function place() {
  await nextTick();
  const trigger = triggerRef.value;
  if (!trigger) return;
  const rect = trigger.getBoundingClientRect();
  const margin = 8;
  const width = Math.min(Math.max(rect.width, props.menuMinWidth), window.innerWidth - margin * 2);
  const height = menuRef.value?.offsetHeight || 180;
  let left = rect.left;
  let top = rect.bottom + 6;
  if (left + width + margin > window.innerWidth) left = Math.max(margin, window.innerWidth - width - margin);
  if (top + height + margin > window.innerHeight && rect.top - height - 6 >= margin) top = rect.top - height - 6;
  position.value = { left, top, width };
}

async function openMenu() {
  if (props.disabled) return;
  const rect = triggerRef.value?.getBoundingClientRect();
  if (rect) {
    position.value = {
      left: rect.left,
      top: rect.bottom + 6,
      width: Math.max(rect.width, props.menuMinWidth),
    };
  }
  open.value = true;
  await place();
  await nextTick();
  const items = menuRef.value?.querySelectorAll('.xd-select-item:not(:disabled)');
  const active = menuRef.value?.querySelector('[aria-selected="true"]');
  (active || items?.[0])?.focus();
}

function close(returnFocus = false) {
  if (!open.value) return;
  open.value = false;
  if (returnFocus) triggerRef.value?.focus();
}

function toggle() {
  if (props.disabled) return;
  if (open.value) close(true);
  else openMenu();
}

function choose(option) {
  if (option.disabled) return;
  if (!isSelected(option)) emit('update:modelValue', option.value);
  close(true);
}

function onTriggerKeydown(event) {
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    if (!open.value) openMenu();
  }
}

function onMenuKeydown(event) {
  const items = [...(menuRef.value?.querySelectorAll('.xd-select-item:not(:disabled)') || [])];
  const current = items.indexOf(document.activeElement);
  if (event.key === 'Escape') {
    event.preventDefault();
    close(true);
  } else if (event.key === 'Tab') {
    close();
  } else if (event.key === 'ArrowDown') {
    event.preventDefault();
    items[Math.min(items.length - 1, current + 1)]?.focus();
  } else if (event.key === 'ArrowUp') {
    event.preventDefault();
    items[Math.max(0, current - 1)]?.focus();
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
  if (triggerRef.value?.contains(event.target) || menuRef.value?.contains(event.target)) return;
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
  <button
    ref="triggerRef"
    v-bind="$attrs"
    class="browse-select xd-select"
    :class="{ open }"
    type="button"
    :disabled="disabled"
    aria-haspopup="listbox"
    :aria-controls="menuId"
    :aria-expanded="open"
    :aria-label="ariaLabel"
    @click="toggle"
    @keydown="onTriggerKeydown"
  >
    <span class="browse-select-prefix" v-if="prefix">{{ stripMinecraftFormatting(prefix) }}</span>
    <span class="xd-select-value">{{ selectedLabel }}</span>
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
  </button>

  <Teleport to="body">
    <Transition name="xd-ctx">
      <div
        v-if="open"
        :id="menuId"
        ref="menuRef"
        class="xd-context-menu xd-select-menu"
        :style="menuStyle"
        role="listbox"
        :aria-label="ariaLabel"
        @contextmenu.prevent
        @keydown="onMenuKeydown"
      >
        <button
          v-for="option in normalizedOptions"
          :key="String(option.value)"
          class="xd-context-item xd-select-item"
          :class="{ active: isSelected(option) }"
          type="button"
          :disabled="option.disabled"
          role="option"
          :aria-selected="isSelected(option)"
          @click="choose(option)"
        >
          <span class="xd-context-icon" aria-hidden="true">
            <svg v-if="isSelected(option)" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5" /></svg>
          </span>
          <span class="xd-context-label">{{ stripMinecraftFormatting(option.label) }}</span>
        </button>
      </div>
    </Transition>
  </Teleport>
</template>
