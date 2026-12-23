//! Shared physical keymap grid renderer for Lighting and Keys views.

/**
 * Render a percentage-positioned physical keymap inside `container`.
 *
 * Returns `{ keyEls, keyById }` so callers can update colors/selection in place.
 */
export function renderKeymapGrid(container, keymap, opts = {}) {
  const keyEls = [];
  const keyById = new Map();
  if (!container || !keymap || !Array.isArray(keymap.keys) || !keymap.keys.length) {
    return { keyEls, keyById };
  }

  const width = Math.max(1, keymap.width);
  const height = Math.max(1, keymap.height);
  const dataAttr = opts.dataAttr || "keyId";
  const includeCoords = Boolean(opts.includeCoords);
  const extraClasses = opts.extraClasses || (() => "");

  container.innerHTML = "";
  container.classList.add("keymap-canvas");
  container.style.aspectRatio = `${width} / ${height}`;

  keymap.keys.forEach((k, i) => {
    const key = document.createElement("div");
    const zoneClass = k.zone ? ` zone-${k.zone}` : "";
    const extra = extraClasses(k, i) || "";
    key.className = `key key-abs${zoneClass}${extra}`;
    key.style.left = `${(k.x / width) * 100}%`;
    key.style.top = `${(k.y / height) * 100}%`;
    key.style.width = `${(k.w / width) * 100}%`;
    key.style.height = `${(k.h / height) * 100}%`;
    key.dataset[dataAttr] = k.id;
    if (includeCoords) {
      key.dataset.zone = k.zone || "";
      key.dataset.x = String((k.x + k.w * 0.5) / width);
      key.dataset.y = String((k.y + k.h * 0.5) / height);
      key.dataset.index = String(i);
    }
    key.title = k.label ? `${k.label} (${k.id})` : k.id;
    if (k.label) key.textContent = k.label;
    keyEls.push(key);
    keyById.set(k.id, key);
    container.appendChild(key);
  });

  return { keyEls, keyById };
}
