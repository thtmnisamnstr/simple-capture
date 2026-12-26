export function focusSelect(el: HTMLInputElement | HTMLTextAreaElement) {
  el.focus();
  el.select();
}

export function borrowFocus(el: HTMLElement) {
  const before = document.activeElement;
  if (el instanceof HTMLDialogElement) el.showModal();
  el.focus({ preventScroll: true });
  return () => {
    const now = document.activeElement;
    const free = !now || now === document.body || el.contains(now);
    if (free && before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
  };
}
