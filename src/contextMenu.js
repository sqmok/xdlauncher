import { invoke } from '@tauri-apps/api/core';
import { reactive } from 'vue';
import { stripMinecraftFormatting } from './minecraftText.js';

const inv = globalThis.__TAURI__?.core?.invoke ?? invoke;

export const contextMenuState = reactive({
  open: false,
  x: 0,
  y: 0,
  items: [],
});

export async function clipboardWrite(text) {
  try {
    await inv('plugin:clipboard-manager|write_text', { text: String(text ?? '') });
    return true;
  } catch {
    try {
      if (navigator.clipboard?.writeText) { await navigator.clipboard.writeText(String(text ?? '')); return true; }
    } catch { /* ignore */ }
    return false;
  }
}

export async function clipboardRead() {
  try {
    const text = await inv('plugin:clipboard-manager|read_text');
    return typeof text === 'string' ? text : '';
  } catch {
    try {
      if (navigator.clipboard?.readText) return await navigator.clipboard.readText();
    } catch { /* ignore */ }
    return '';
  }
}

export function closeContextMenu() {
  contextMenuState.open = false;
  contextMenuState.items = [];
}

export function openContextMenu(x, y, items) {
  contextMenuState.items = items.map((item) => ({ ...item, label: stripMinecraftFormatting(item.label), shortcut: stripMinecraftFormatting(item.shortcut) }));
  contextMenuState.x = x;
  contextMenuState.y = y;
  contextMenuState.open = true;
}

function isEditable(el) {
  if (!el) return false;
  const tag = el.tagName;
  if (tag === 'TEXTAREA') return !el.disabled && !el.readOnly;
  if (tag === 'INPUT') {
    const type = (el.type || 'text').toLowerCase();
    return ['text', 'password', 'search', 'number', 'email', 'url', 'tel', 'date', 'time', 'datetime-local'].includes(type) && !el.disabled && !el.readOnly;
  }
  return !!el.isContentEditable && el.getAttribute('aria-readonly') !== 'true';
}

function editableOf(node) {
  const el = node?.nodeType === 1 ? node : node?.parentElement;
  if (!el) return null;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') return el;
  const host = el.closest?.('[contenteditable="true"], [contenteditable=""]');
  return host || null;
}

function fieldSelection(el) {
  try {
    return { start: el.selectionStart ?? 0, end: el.selectionEnd ?? 0, text: String(el.value ?? '') };
  } catch {
    return { start: 0, end: 0, text: '' };
  }
}

function pageSelectionText() {
  try { return String(window.getSelection?.()?.toString() || ''); } catch { return ''; }
}

async function copySelection(el) {
  if (el?.tagName === 'INPUT' && el.type === 'password') return;
  if (el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')) {
    const { start, end, text } = fieldSelection(el);
    if (end > start) await clipboardWrite(text.slice(start, end));
    return;
  }
  const selected = pageSelectionText();
  if (selected) await clipboardWrite(selected);
}

async function cutSelection(el) {
  if (!el || !isEditable(el) || (el.tagName === 'INPUT' && el.type === 'password')) return;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
    const { start, end, text } = fieldSelection(el);
    if (end <= start) return;
    // Удаляем только после успешного копирования: иначе при недоступном
    // буфере обмена «Вырезать» просто потеряет текст.
    if (!(await clipboardWrite(text.slice(start, end)))) return;
    // Пока копировалось, значение могло измениться — не режем по старым индексам.
    if (String(el.value ?? '') !== text) return;
    try {
      el.setRangeText('', start, end, 'end');
    } catch {
      el.value = text.slice(0, start) + text.slice(end);
      el.setSelectionRange(start, start);
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return;
  }
  if (el.isContentEditable) {
    const selected = pageSelectionText();
    if (!selected) return;
    if (!(await clipboardWrite(selected))) return;
    if (pageSelectionText() !== selected) return;
    try { document.execCommand('delete'); } catch { /* ignore */ }
    el.dispatchEvent(new InputEvent('input', { bubbles: true }));
  }
}

async function pasteInto(el) {
  if (!el || !isEditable(el)) return;
  const text = await clipboardRead();
  if (!text) return;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
    const { start, end } = fieldSelection(el);
    try {
      el.setRangeText(text, start, end, 'end');
    } catch {
      el.value = String(el.value ?? '').slice(0, start) + text + String(el.value ?? '').slice(end);
      el.setSelectionRange(start + text.length, start + text.length);
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return;
  }
  if (el.isContentEditable) {
    try {
      el.focus();
      document.execCommand('insertText', false, text);
    } catch { /* ignore */ }
    el.dispatchEvent(new InputEvent('input', { bubbles: true }));
  }
}

function selectAllIn(el) {
  if (el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')) {
    el.focus();
    try { el.select(); } catch { /* ignore */ }
    return;
  }
  if (el && el.isContentEditable) {
    el.focus();
    const range = document.createRange();
    range.selectNodeContents(el);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    return;
  }
  const main = document.querySelector('.main');
  if (!main) return;
  const range = document.createRange();
  range.selectNodeContents(main);
  const selection = window.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}

function buildItems(event) {
  const target = event.target;
  const editable = editableOf(target);
  const canEdit = !!editable && isEditable(editable);
  const input = editable && (editable.tagName === 'INPUT' || editable.tagName === 'TEXTAREA') ? editable : null;
  const isPassword = input?.tagName === 'INPUT' && input.type === 'password';
  const selection = input ? fieldSelection(input) : null;
  const selectedText = input ? (isPassword ? '' : selection.text.slice(selection.start, selection.end)) : pageSelectionText();
  const hasSelection = selectedText.length > 0;

  if (editable) {
    return [
      { id: 'cut', label: 'Вырезать', shortcut: 'Ctrl+X', disabled: !canEdit || isPassword || !hasSelection, run: () => cutSelection(editable) },
      { id: 'copy', label: 'Копировать', shortcut: 'Ctrl+C', disabled: isPassword || !hasSelection, run: () => copySelection(editable) },
      { id: 'paste', label: 'Вставить', shortcut: 'Ctrl+V', disabled: !canEdit, run: () => pasteInto(editable) },
      { separator: true },
      { id: 'select-all', label: 'Выделить всё', shortcut: 'Ctrl+A', disabled: !!input?.disabled, run: () => selectAllIn(editable) },
    ];
  }
  return [
    { id: 'copy', label: 'Копировать', shortcut: 'Ctrl+C', disabled: !hasSelection, run: () => copySelection(null) },
    { separator: true },
    { id: 'select-all', label: 'Выделить всё', shortcut: 'Ctrl+A', run: () => selectAllIn(null) },
  ];
}

export function handleGlobalContextMenu(event) {
  if (event.defaultPrevented) return;
  event.preventDefault();
  const items = buildItems(event);
  openContextMenu(event.clientX, event.clientY, items);
}
