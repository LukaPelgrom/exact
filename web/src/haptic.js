function hapticCue(kind) {
  if (!navigator.vibrate || !hapticKinds.includes(kind)) return;
  if (kind === 'selection') navigator.vibrate(5);
  else if (kind.startsWith('impact')) navigator.vibrate(12);
  else if (kind === 'error') navigator.vibrate([12, 60, 12, 60, 12]);
  else navigator.vibrate([12, 60, 12]);
}
