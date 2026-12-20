<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { contextMenuState, closeContextMenu, handleGlobalContextMenu } from '../contextMenu.js';

const menuRef = ref(null);
const position = ref({ left: 0, top: 0 });
let previouslyFocused = null;

const style = computed(() => ({ left: `${position.value.left}px`, top: `${position.value.top}px` }));

async function place() {
  await nextTick();
  const el = menuRef.value;
  const width = el?.offsetWidth || 220;
  const height = el?.offsetHeight || 160;
  const margin = 8;
  let left = contextMenuState.x;
  let top = contextMenuState.y;
  if (left + width + margin > window.innerWidth) left = Math.max(margin, window.innerWidth - width - margin);
  if (top + height + margin > window.innerHeight) top = Math.max(margin, window.innerHeight - height - margin);
  position.value = { left, top };
}

watch(() => contextMenuState.open, (open) => {
  if (open) {
    previouslyFocused = document.activeElement;
    place();
  }
});

function runItem(item) {
  if (item.disabled) return;
  const target = previouslyFocused;
  closeContextMenu();
  if (target?.isConnected) target.focus?.();
  try { item.run?.(); } catch { /* ignore */ }
}

function onPointerDown(event) {
  if (!contextMenuState.open) return;
  if (menuRef.value && menuRef.value.contains(event.target)) return;
  closeContextMenu();
}
function onKeyDown(event) {
  if (!contextMenuState.open) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    const target = previouslyFocused;
    closeContextMenu();
    if (target?.isConnected) target.focus?.();
    return;
  }
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
  const items = [...(menuRef.value?.querySelectorAll('.xd-context-item:not(:disabled)') || [])];
  if (!items.length) return;
  const current = items.indexOf(document.activeElement);
  if (current === -1 && event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
  event.preventDefault();
  if (event.key === 'Home') items[0].focus();
  else if (event.key === 'End') items[items.length - 1].focus();
  else if (event.key === 'ArrowDown') items[current === -1 ? 0 : Math.min(items.length - 1, current + 1)].focus();
  else items[current === -1 ? items.length - 1 : Math.max(0, current - 1)].focus();
}
function onScroll() { if (contextMenuState.open) closeContextMenu(); }
function onResize() { if (contextMenuState.open) closeContextMenu(); }

onMounted(() => {
  window.addEventListener('contextmenu', handleGlobalContextMenu);
  window.addEventListener('pointerdown', onPointerDown, true);
  window.addEventListener('keydown', onKeyDown, true);
  window.addEventListener('scroll', onScroll, true);
  window.addEventListener('resize', onResize);
  window.addEventListener('blur', closeContextMenu);
});
onUnmounted(() => {
  window.removeEventListener('contextmenu', handleGlobalContextMenu);
  window.removeEventListener('pointerdown', onPointerDown, true);
  window.removeEventListener('keydown', onKeyDown, true);
  window.removeEventListener('scroll', onScroll, true);
  window.removeEventListener('resize', onResize);
  window.removeEventListener('blur', closeContextMenu);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="xd-ctx">
      <div v-if="contextMenuState.open" ref="menuRef" class="xd-context-menu" :style="style" role="menu" aria-label="Контекстное меню" @contextmenu.prevent>
        <template v-for="(item, index) in contextMenuState.items" :key="item.id || `sep-${index}`">
          <div v-if="item.separator" class="xd-context-sep" role="separator"></div>
          <button v-else class="xd-context-item" :class="{ danger: item.danger }" type="button" role="menuitem" :disabled="item.disabled" @click="runItem(item)">
            <span class="xd-context-icon" aria-hidden="true">
              <svg v-if="item.id === 'cut'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12"/></svg>
              <svg v-else-if="item.id === 'copy'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
              <svg v-else-if="item.id === 'paste'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/><rect x="8" y="2" width="8" height="4" rx="1"/></svg>
              <svg v-else-if="item.id === 'select-all'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7V4h3M20 7V4h-3M4 17v3h3M20 17v3h-3M9 9h6v6H9z"/></svg>
              <svg v-else viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/></svg>
            </span>
            <span class="xd-context-label">{{ item.label }}</span>
            <span class="xd-context-shortcut" v-if="item.shortcut">{{ item.shortcut }}</span>
          </button>
        </template>
      </div>
    </Transition>
  </Teleport>
</template>
