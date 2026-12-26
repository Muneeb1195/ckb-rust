/* ckb-rust GUI — talks to the daemon through Tauri commands (D-Bus proxy). */

import { renderKeymapGrid } from "./keymap.js";

const tauriInvoke = window.__TAURI__?.core?.invoke?.bind(window.__TAURI__.core);
const invoke = tauriInvoke || (async (cmd) => {
  throw new Error(`Tauri bridge unavailable (${cmd})`);
});

const $ = (id) => document.getElementById(id);

const EFFECTS = [
  { id: "off", label: "Off", desc: "Hardware lighting", kind: "off", swatch: "off", category: "ambient", uses: [] },
  { id: "solid", label: "Solid", desc: "Single color", kind: "static", swatch: "solid", category: "ambient", uses: ["c1"] },
  { id: "rainbow", label: "Rainbow", desc: "Flowing spectrum", kind: "rainbow", swatch: "rainbow", category: "dynamic", uses: [], speed: 0.2, min: 0.05, max: 1.5, step: 0.05 },
  { id: "breathing", label: "Breathing", desc: "Soft fade", kind: "breathing", swatch: "breathing", category: "dynamic", uses: ["c1"], speed: 0.5, min: 0.1, max: 2, step: 0.05 },
  { id: "wave", label: "Wave", desc: "Traveling wave", kind: "wave", swatch: "wave", category: "dynamic", uses: ["c1"], speed: 0.5, min: 0.1, max: 2, step: 0.05 },
  { id: "gradient", label: "Gradient", desc: "Two-color blend", kind: "gradient", swatch: "gradient", category: "ambient", uses: ["c1", "c2"] },
  { id: "pulse", label: "Pulse", desc: "Sharp heartbeat", kind: "pulse", swatch: "pulse", category: "dynamic", uses: ["c1"], speed: 0.8, min: 0.2, max: 3, step: 0.05 },
  { id: "comet", label: "Comet", desc: "Sweeping tail", kind: "comet", swatch: "comet", category: "dynamic", uses: ["c1"], speed: 0.5, min: 0.1, max: 2, step: 0.05 },
  { id: "visor", label: "Visor", desc: "Color band sweep", kind: "visor", swatch: "visor", category: "dynamic", uses: ["c1", "c2"], speed: 0.4, min: 0.1, max: 2, step: 0.05 },
  { id: "raindrops", label: "Raindrops", desc: "Random sparkles", kind: "raindrops", swatch: "raindrops", category: "dynamic", uses: ["c1"], speed: 0.8, min: 0.2, max: 3, step: 0.05 },
  { id: "reactive", label: "Reactive", desc: "Flash on keypress", kind: "reactive", swatch: "reactive", category: "reactive", uses: ["c1", "c2"], speed: 2, min: 0.5, max: 5, step: 0.25, speedLabel: "Fade speed" },
  { id: "ripple", label: "Ripple", desc: "Expanding key ring", kind: "ripple", swatch: "reactive", category: "reactive", uses: ["c1", "c2"], speed: 1.5, min: 0.4, max: 4, step: 0.1, speedLabel: "Wave speed" },
  { id: "audio", label: "Audio", desc: "PipeWire visualizer", kind: "audio", swatch: "rainbow", category: "sensors", uses: ["c1", "c2"] },
  { id: "screen", label: "Screen", desc: "Desktop ambilight", kind: "screen", swatch: "gradient", category: "sensors", uses: [] },
  { id: "thermal", label: "Thermal", desc: "CPU temperature", kind: "thermal", swatch: "thermal", category: "sensors", uses: [] },
  { id: "load", label: "CPU Load", desc: "System activity", kind: "load", swatch: "load", category: "sensors", uses: [] },
];
const EFFECT_MAP = Object.fromEntries(EFFECTS.map((fx) => [fx.id, fx]));
const LAYER_EFFECTS = EFFECTS.filter((fx) => fx.id !== "off");

const BRIGHT_NAMES = ["Off", "Low", "Medium", "High"];
const BRIGHT_DIM = [0.2, 0.5, 0.78, 1];

const PAGES = {
  lighting: ["Lighting", "Design how your keyboard glows."],
  keys: ["Keys & Wheel", "Remap G-keys, record macros, and set the Control Wheel."],
  profiles: ["Profiles", "Save your favourite looks and switch instantly."],
  device: ["Device", "Hardware details and performance settings."],
};

const WHEEL_LABELS = {
  volume: "Volume",
  brightness: "Brightness",
  scroll: "Scroll",
  track: "Track",
  zoom: "Zoom",
  app_switch: "App Switch",
};

const KEY_CODE_MAP = {
  Escape: 1, Digit1: 2, Digit2: 3, Digit3: 4, Digit4: 5, Digit5: 6, Digit6: 7, Digit7: 8, Digit8: 9, Digit9: 10, Digit0: 11,
  Minus: 12, Equal: 13, Backspace: 14, Tab: 15,
  KeyQ: 16, KeyW: 17, KeyE: 18, KeyR: 19, KeyT: 20, KeyY: 21, KeyU: 22, KeyI: 23, KeyO: 24, KeyP: 25,
  BracketLeft: 26, BracketRight: 27, Enter: 28, ControlLeft: 29,
  KeyA: 30, KeyS: 31, KeyD: 32, KeyF: 33, KeyG: 34, KeyH: 35, KeyJ: 36, KeyK: 37, KeyL: 38,
  Semicolon: 39, Quote: 40, Backquote: 41, ShiftLeft: 42, Backslash: 43,
  KeyZ: 44, KeyX: 45, KeyC: 46, KeyV: 47, KeyB: 48, KeyN: 49, KeyM: 50,
  Comma: 51, Period: 52, Slash: 53, ShiftRight: 54, AltLeft: 56, Space: 57, CapsLock: 58,
  F1: 59, F2: 60, F3: 61, F4: 62, F5: 63, F6: 64, F7: 65, F8: 66, F9: 67, F10: 68, F11: 87, F12: 88,
  ControlRight: 97, AltRight: 100, Home: 102, ArrowUp: 103, PageUp: 104, ArrowLeft: 105, ArrowRight: 106, End: 107, ArrowDown: 108, PageDown: 109, Insert: 110, Delete: 111,
  MetaLeft: 125, MetaRight: 126, ContextMenu: 127,
  AudioVolumeMute: 113, AudioVolumeDown: 114, AudioVolumeUp: 115,
};

const state = {
  effectId: "off",
  effectCategory: "all",
  lightingMode: "effects", // "effects" | "perkey"
  color1: "#4f8cff",
  color2: "#ff4d8d",
  paintColor: "#4f8cff",
  brush: false,
  speed: 0.2,
  brightness: 3,
  brightnessPct: 100,
  current: "off",
  composite: false,
  devices: [],
  profiles: [],
  details: null,
  layers: [],
  keymap: null,
  selectedKeys: new Set(),
  perKeyColors: new Map(), // keyId -> "#rrggbb"
  bindings: {},
  wheelMode: "volume",
  wheelProfiles: [],
  editingWheelIdx: -1,
  selectedBindKey: "g1",
  capturedCodes: [],
  macroSteps: [],
  capturingKey: false,
  recordingMacro: false,
  macroLastTime: 0,
};

let keyEls = [];
let keyById = new Map();
let applySeq = 0;
let applyTimer = null;
let perKeyTimer = null;
let brightTimer = null;
let toastTimer = null;
let dragState = null;

/* ───────────────────────────── Helpers ───────────────────────────── */

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

function hexToRgb(hex) {
  const h = String(hex || "").replace("#", "");
  if (!/^[0-9a-fA-F]{6}$/.test(h)) return [79, 140, 255];
  return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
}

function mix(c1, c2, f) {
  const f2 = Math.max(0, Math.min(1, f));
  return c1.map((v, i) => Math.round(v * (1 - f2) + c2[i] * f2));
}

function hslToRgb(h, s, l) {
  const hue2rgb = (p, q, t) => {
    let tt = t;
    if (tt < 0) tt += 1;
    if (tt > 1) tt -= 1;
    if (tt < 1 / 6) return p + (q - p) * 6 * tt;
    if (tt < 1 / 2) return q;
    if (tt < 2 / 3) return p + (q - p) * (2 / 3 - tt) * 6;
    return p;
  };
  const hh = ((h % 1) + 1) % 1;
  if (s === 0) {
    const v = Math.round(l * 255);
    return [v, v, v];
  }
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  return [
    Math.round(hue2rgb(p, q, hh + 1 / 3) * 255),
    Math.round(hue2rgb(p, q, hh) * 255),
    Math.round(hue2rgb(p, q, hh - 1 / 3) * 255),
  ];
}

function fmtSpeed(v) {
  const s = Number(v).toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
  return s === "" ? "0" : s;
}

function speedSuffix(speed, fx) {
  if (fx.speed == null || Math.abs(Number(speed) - fx.speed) < 0.005) return "";
  return ":" + fmtSpeed(speed);
}

function updateRangeFill(el) {
  const min = Number(el.min);
  const max = Number(el.max);
  const val = Number(el.value);
  const pct = max > min ? ((val - min) / (max - min)) * 100 : 0;
  el.style.setProperty("--pct", `${pct}%`);
}

function setStatus(text, kind = "") {
  const el = $("status");
  el.className = "status" + (kind ? " " + kind : "");
  $("status-text").textContent = text;
  const dot = document.querySelector(".side-device-dot");
  if (dot) dot.classList.toggle("offline", kind === "err");
}

function toast(message, kind = "") {
  const el = $("toast");
  el.textContent = message;
  el.className = "toast show" + (kind ? " " + kind : "");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("show"), 2600);
}

/* ───────────────────────────── Spec building / parsing ───────────────────────────── */

function buildSpecFrom(fx, c1, c2, speed) {
  const suffix = speedSuffix(speed, fx);
  switch (fx.kind) {
    case "off":
      return "off";
    case "static":
      return `static:${c1}`;
    case "rainbow":
      return `rainbow${suffix}`;
    case "breathing":
    case "wave":
    case "pulse":
    case "comet":
    case "raindrops":
      return `${fx.kind}:${c1}${suffix}`;
    case "gradient":
      return `gradient:${c1}-${c2}`;
    case "visor":
      return `visor:${c1}-${c2}${suffix}`;
    case "reactive":
      return `reactive:${c1}-${c2}${suffix}`;
    case "ripple":
      return `ripple:${c1}-${c2}${suffix}`;
    case "audio":
      return `audio:${c1}-${c2}`;
    case "screen":
      return "screen";
    case "thermal":
      return "thermal";
    case "load":
      return "load";
    default:
      return "off";
  }
}

function currentSpec() {
  const fx = EFFECT_MAP[state.effectId] || EFFECT_MAP.off;
  return buildSpecFrom(fx, state.color1, state.color2, state.speed);
}

function buildPerKeySpec() {
  const entries = [...state.perKeyColors.entries()]
    .filter(([, color]) => /^#[0-9a-fA-F]{6}$/.test(color))
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([k, color]) => `${k}=${color.toLowerCase()}`);
  return `perkey:${entries.join(";")}`;
}

function parseSpec(spec) {
  if (!spec || spec === "off") return { effectId: "off" };
  if (spec.startsWith("perkey:")) {
    const map = new Map();
    const rest = spec.slice("perkey:".length).trim();
    if (rest) {
      for (const pair of rest.split(";")) {
        const idx = pair.indexOf("=");
        if (idx <= 0) continue;
        const k = pair.slice(0, idx).trim().toLowerCase();
        let c = pair.slice(idx + 1).trim().toLowerCase();
        if (!c.startsWith("#")) c = "#" + c;
        if (/^#[0-9a-f]{6}$/.test(c)) map.set(k, c);
      }
    }
    return { effectId: "perkey", perKeyColors: map };
  }
  if (spec.includes(",") || spec.includes("@") || spec.includes("|")) return null;
  const parts = String(spec).trim().split(":");
  const kind = parts[0];
  const byColor = ["breathing", "wave", "pulse", "comet", "raindrops"];
  const normHex = (v) => {
    const s = String(v || "").toLowerCase();
    return s.startsWith("#") ? s : "#" + s;
  };
  if (kind === "static" || kind === "solid") {
    return { effectId: "solid", color1: normHex(parts[1]) };
  }
  if (kind === "rainbow") {
    return { effectId: "rainbow", speed: parts[1] ? Number(parts[1]) : EFFECT_MAP.rainbow.speed };
  }
  if (byColor.includes(kind)) {
    const fx = EFFECT_MAP[kind];
    return { effectId: kind, color1: normHex(parts[1]), speed: parts[2] ? Number(parts[2]) : fx.speed };
  }
  if (kind === "gradient") {
    const [a, b] = (parts[1] || "").split("-");
    return { effectId: "gradient", color1: normHex(a), color2: normHex(b) };
  }
  if (kind === "visor" || kind === "reactive" || kind === "ripple") {
    const fx = EFFECT_MAP[kind];
    const [a, b] = (parts[1] || "").split("-");
    return { effectId: kind, color1: normHex(a), color2: normHex(b), speed: parts[2] ? Number(parts[2]) : fx.speed };
  }
  if (kind === "audio") {
    if (!parts[1]) return { effectId: "audio", color1: "#00e5ff", color2: "#ff4d8d" };
    const [a, b] = parts[1].split("-");
    return { effectId: "audio", color1: normHex(a), color2: normHex(b) };
  }
  if (kind === "screen" || kind === "thermal" || kind === "load") return { effectId: kind };
  return null;
}

function syncFromSpec(spec) {
  const parsed = parseSpec(spec || "off");
  if (!parsed) return false;
  if (parsed.effectId === "perkey") {
    state.effectId = "perkey";
    state.perKeyColors = parsed.perKeyColors || new Map();
    return true;
  }
  state.effectId = parsed.effectId;
  if (parsed.color1) state.color1 = parsed.color1.toLowerCase();
  if (parsed.color2) state.color2 = parsed.color2.toLowerCase();
  const fx = EFFECT_MAP[state.effectId];
  state.speed = parsed.speed != null && Number.isFinite(parsed.speed) ? parsed.speed : fx?.speed ?? 0.2;
  return true;
}

/* ───────────────────────────── Keyboard preview ───────────────────────────── */

const KB_ROWS = [
  [["Esc", 1.25], ["", 0.5, true], ["F1"], ["F2"], ["F3"], ["F4"], ["", 0.4, true], ["F5"], ["F6"], ["F7"], ["F8"], ["", 0.4, true], ["F9"], ["F10"], ["F11"], ["F12"], ["", 0.5, true], ["PrtSc", 1.1], ["ScrLk"], ["Pause"]],
  [["`"], ["1"], ["2"], ["3"], ["4"], ["5"], ["6"], ["7"], ["8"], ["9"], ["0"], ["-"], ["="], ["Bksp", 1.9], ["Ins"], ["Home"], ["PgUp"], ["Num"], ["/"], ["*"], ["-"]],
  [["Tab", 1.45], ["Q"], ["W"], ["E"], ["R"], ["T"], ["Y"], ["U"], ["I"], ["O"], ["P"], ["["], ["]"], ["\\", 1.35], ["Del"], ["End"], ["PgDn"], ["7"], ["8"], ["9"], ["+", 1.0]],
  [["Caps", 1.75], ["A"], ["S"], ["D"], ["F"], ["G"], ["H"], ["J"], ["K"], ["L"], [";"], ["'"], ["Enter", 2.05], ["", 0.5, true], ["4"], ["5"], ["6"]],
  [["Shift", 2.25], ["Z"], ["X"], ["C"], ["V"], ["B"], ["N"], ["M"], [","], ["."], ["/"], ["Shift", 2.1], ["", 0.5, true], ["↑"], ["1"], ["2"], ["3"]],
  [["Ctrl", 1.25], ["Win", 1.15], ["Alt", 1.15], ["", 5.9], ["Alt", 1.15], ["Fn", 1.05], ["Menu", 1.05], ["Ctrl", 1.25], ["←"], ["↓"], ["→"], ["0", 1.2], ["."]],
];

function buildKeyboard() {
  const kb = $("keyboard");
  kb.innerHTML = "";
  keyEls = [];
  keyById = new Map();

  if (state.keymap && Array.isArray(state.keymap.keys) && state.keymap.keys.length) {
    const rendered = renderKeymapGrid(kb, state.keymap, {
      dataAttr: "keyId",
      includeCoords: true,
      extraClasses: (k) => (state.selectedKeys.has(k.id) ? " selected" : ""),
    });
    keyEls = rendered.keyEls;
    keyById = rendered.keyById;
    return;
  }

  kb.classList.remove("keymap-canvas");
  kb.style.removeProperty("aspect-ratio");
  let index = 0;
  KB_ROWS.forEach((row) => {
    const rowEl = document.createElement("div");
    rowEl.className = "kb-row";
    row.forEach(([label, width = 1, blank = false]) => {
      const key = document.createElement("div");
      key.className = "key" + (blank ? " blank" : "");
      key.style.setProperty("--w", width);
      if (label) key.textContent = label;
      const id = (label || `k${index}`).toLowerCase();
      key.dataset.keyId = id;
      key.dataset.index = String(index++);
      keyEls.push(key);
      keyById.set(id, key);
      rowEl.appendChild(key);
    });
    kb.appendChild(rowEl);
  });
}

function updateSelectionUI() {
  const count = state.selectedKeys.size;
  const badge = $("selection-count");
  if (badge) {
    badge.textContent = `${count} selected`;
    badge.classList.toggle("hidden", count === 0);
  }
  keyEls.forEach((el) => {
    el.classList.toggle("selected", state.selectedKeys.has(el.dataset.keyId));
  });
}

function setLightingMode(mode) {
  state.lightingMode = mode === "perkey" ? "perkey" : "effects";
  document.querySelectorAll("#lighting-mode-toggle .seg-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.mode === state.lightingMode);
  });
  $("perkey-toolbar")?.classList.toggle("hidden", state.lightingMode !== "perkey");
  $("effects-panel")?.classList.toggle("hidden", state.lightingMode === "perkey");
  paintKeyboard();
}

function paintKeyboard() {
  const isPerKeyView = state.lightingMode === "perkey" || state.effectId === "perkey";
  const fx = EFFECT_MAP[state.effectId] || EFFECT_MAP.off;
  const kind = isPerKeyView ? "perkey" : state.composite ? "rainbow" : fx.kind;
  const c1 = hexToRgb(state.color1);
  const c2 = hexToRgb(state.color2);
  const root = document.documentElement;
  root.style.setProperty("--c1", state.color1);
  root.style.setProperty("--c2", state.color2);
  root.style.setProperty("--c1-rgb", c1.join(", "));
  root.style.setProperty("--c2-rgb", c2.join(", "));

  const wrap = $("keyboard-wrap");
  wrap.className = "keyboard-wrap preview-" + (kind === "perkey" ? "static" : kind);
  const dim = kind === "off" ? 1 : Math.max(0.18, (state.brightnessPct ?? 100) / 100);
  wrap.style.setProperty("--dim", String(dim));

  const count = Math.max(1, keyEls.length - 1);
  keyEls.forEach((key, i) => {
    const f = key.dataset.x != null ? Number(key.dataset.x) : i / count;
    let rgb = c1;
    let alpha = 0.9;
    let glow = 0.45;
    if (kind === "perkey") {
      const hex = state.perKeyColors.get(key.dataset.keyId);
      if (!hex) {
        key.style.removeProperty("--kc");
        key.style.removeProperty("--ka");
        key.style.removeProperty("--glow");
        return;
      }
      rgb = hexToRgb(hex);
      alpha = 0.95;
      glow = 0.52;
      key.style.setProperty("--kc", rgb.join(", "));
      key.style.setProperty("--ka", String(alpha));
      key.style.setProperty("--glow", String(glow));
      return;
    }
    switch (kind) {
      case "off":
        key.style.removeProperty("--kc");
        key.style.removeProperty("--ka");
        key.style.removeProperty("--glow");
        return;
      case "static":
        rgb = c1;
        alpha = 0.95;
        glow = 0.55;
        break;
      case "rainbow":
        rgb = hslToRgb(f * 0.85, 0.82, 0.56);
        alpha = 0.92;
        glow = 0.45;
        break;
      case "gradient":
        rgb = mix(c1, c2, f);
        alpha = 0.92;
        glow = 0.5;
        break;
      case "breathing":
        alpha = 0.5;
        glow = 0.55;
        break;
      case "pulse":
        alpha = 0.5;
        glow = 0.55;
        break;
      case "wave":
      case "comet":
        alpha = 0.32;
        glow = 0.22;
        break;
      case "visor":
        alpha = 0.55;
        glow = 0.3;
        break;
      case "raindrops":
        alpha = 0.26;
        glow = 0.16;
        break;
      case "reactive":
      case "ripple":
        rgb = c1;
        alpha = 0.72;
        glow = 0.4;
        break;
      case "audio":
        rgb = mix(c1, c2, Math.abs(Math.sin(f * Math.PI * 5)));
        alpha = 0.85;
        glow = 0.45;
        break;
      case "screen":
        rgb = hslToRgb(0.55 + f * 0.25, 0.72, 0.56);
        alpha = 0.85;
        glow = 0.45;
        break;
      case "thermal":
        rgb = hslToRgb(0.62 - f * 0.62, 0.9, 0.58);
        alpha = 0.9;
        glow = 0.45;
        break;
      case "load":
        rgb = hslToRgb(0.33 - f * 0.33, 0.9, 0.58);
        alpha = 0.9;
        glow = 0.45;
        break;
      default:
        break;
    }
    key.style.setProperty("--kc", rgb.join(", "));
    key.style.setProperty("--ka", String(alpha));
    key.style.setProperty("--glow", String(glow));
  });
}

/* ───────────────────────────── Lighting UI ───────────────────────────── */

function humanEffectSummary(spec) {
  if (!spec || spec === "off") return "Hardware mode";
  if (spec.startsWith("perkey:")) {
    const count = spec.slice(7).split(";").filter(Boolean).length;
    return `Per-Key (${count} keys)`;
  }
  if (spec.includes(",")) {
    const parts = spec.split(",").filter(Boolean).length;
    return `Composite (${parts} layers)`;
  }
  const head = spec.split(":")[0];
  const fx = EFFECT_MAP[head];
  return fx ? `${fx.label}${spec.includes(":") ? " · " + spec.split(":").slice(1).join(":") : ""}` : spec;
}

function setWinLockUI(locked) {
  const cb = $("winlock-checkbox");
  const lbl = $("winlock-label");
  if (cb) cb.checked = Boolean(locked);
  if (lbl) lbl.textContent = locked ? "Locked" : "Unlocked";
}

function renderGallery() {
  const grid = $("fx-grid");
  const list = state.effectCategory === "all"
    ? EFFECTS
    : EFFECTS.filter((fx) => fx.category === state.effectCategory);
  grid.innerHTML = list.map(
    (fx) => `
      <button class="fx-card" data-effect="${fx.id}" type="button">
        <span class="fx-swatch swatch-${fx.swatch}"></span>
        <span class="fx-text">
          <span class="fx-name">${fx.label}</span>
          <span class="fx-desc">${fx.desc}</span>
        </span>
      </button>`
  ).join("");
  updateGallery();
}

function updateGallery() {
  const active = state.composite ? null : state.effectId;
  document.querySelectorAll(".fx-card").forEach((card) => {
    card.classList.toggle("active", card.dataset.effect === active);
  });
}

function renderTune() {
  const fx = EFFECT_MAP[state.effectId] || EFFECT_MAP.off;
  $("row-color1").classList.toggle("hidden", !fx.uses.includes("c1"));
  $("row-color2").classList.toggle("hidden", !fx.uses.includes("c2"));
  $("row-speed").classList.toggle("hidden", fx.speed == null);

  $("color1").value = state.color1;
  $("color1-hex").value = state.color1;
  $("color2").value = state.color2;
  $("color2-hex").value = state.color2;

  if (fx.speed != null) {
    const slider = $("speed");
    slider.min = fx.min;
    slider.max = fx.max;
    slider.step = fx.step;
    slider.value = state.speed;
    updateRangeFill(slider);
    $("speed-label").textContent = fx.speedLabel || "Speed";
    $("speed-value").textContent = Number(state.speed).toFixed(2);
  }
  $("tune-hint").textContent =
    fx.id === "off"
      ? "No software effect is running; hardware lighting is active."
      : fx.desc + (fx.uses.includes("c2") ? " · uses both colors" : "");
}

function updateCurrentUI() {
  const off = !state.current || state.current === "off";
  const isPerKey = state.effectId === "perkey" && !state.composite;
  const label = state.composite
    ? "Custom mix"
    : isPerKey
      ? `Per-Key (${state.perKeyColors.size})`
      : (EFFECT_MAP[state.effectId] || EFFECT_MAP.off).label;
  $("current-effect").textContent = state.current || "off";
  $("save-effect").textContent = state.current || "off";
  $("save-brightness").textContent = BRIGHT_NAMES[state.brightness] ?? "High";
  $("current-pill").textContent = label;
  $("current-pill").classList.toggle("accent", !off);

  const badge = $("mode-badge");
  badge.textContent = off ? "Hardware mode" : "Software mode";
  badge.className = "mode-badge " + (off ? "hardware" : "software");
  const hwBtn = $("hw-mode-btn");
  if (hwBtn) hwBtn.classList.toggle("hidden", off);
  const rightBar = $("lighting-hover-right");
  if (rightBar) rightBar.textContent = `${state.brightnessPct ?? 100}% brightness`;
  const devMode = $("dev-mode");
  devMode.textContent = off ? "Hardware mode" : "Software mode";
  devMode.className = "mode-badge " + (off ? "hardware" : "software");
  $("stat-mode").textContent = off ? "Hardware" : "Software";
  $("stat-effect").textContent = state.composite ? "Custom mix" : label;
  const saveEl = $("save-effect");
  if (saveEl) saveEl.textContent = humanEffectSummary(state.current || "off");
}

function updateBrightnessUI() {
  const pct = Math.max(0, Math.min(100, Math.round(Number(state.brightnessPct ?? 100))));
  state.brightnessPct = pct;
  state.brightness = pct === 0 ? 0 : pct < 50 ? 1 : pct < 84 ? 2 : 3;
  const slider = $("brightness-slider");
  if (slider) {
    slider.value = String(pct);
    updateRangeFill(slider);
  }
  const out = $("brightness-value");
  if (out) out.textContent = `${pct}%`;
  $("stat-bright").textContent = `${pct}%`;
  const small = $("stat-bright")?.parentElement?.querySelector("small");
  if (small) small.textContent = BRIGHT_NAMES[state.brightness] ?? "High";
  $("save-brightness").textContent = `${pct}%`;
}

function renderLighting() {
  renderTune();
  updateGallery();
  updateCurrentUI();
  updateBrightnessUI();
  paintKeyboard();
}

function updatePreviewOnly() {
  updateGallery();
  updateCurrentUI();
  paintKeyboard();
}

function scheduleApply() {
  clearTimeout(applyTimer);
  applyTimer = setTimeout(() => applyEffect(currentSpec(), { silent: true, syncTune: false }), 160);
}

async function applyEffect(spec, opts = {}) {
  const seq = ++applySeq;
  try {
    const name = await invoke("set_effect", { spec });
    if (seq !== applySeq) return;
    state.current = name;
    const simple = syncFromSpec(name);
    state.composite = !simple;
    if (opts.syncTune !== false) renderTune();
    updatePreviewOnly();
    updateBrightnessUI();
    setStatus("Connected", "ok");
    if (opts.toast) toast(opts.toast, "ok");
  } catch (err) {
    if (seq !== applySeq) return;
    setStatus("Daemon error", "err");
    toast(String(err), "err");
  }
}

function selectEffect(id) {
  const fx = EFFECT_MAP[id];
  if (!fx) return;
  clearTimeout(applyTimer);
  state.effectId = id;
  state.composite = false;
  if (fx.speed != null) state.speed = fx.speed;
  renderTune();
  updateGallery();
  updateCurrentUI();
  paintKeyboard();
  applyEffect(currentSpec());
}

function scheduleBrightnessPercent(pct) {
  state.brightnessPct = pct;
  updateBrightnessUI();
  paintKeyboard();
  clearTimeout(brightTimer);
  brightTimer = setTimeout(async () => {
    try {
      await invoke("set_brightness_percent", { pct });
      setStatus("Connected", "ok");
    } catch (err) {
      setStatus("Daemon error", "err");
      toast(String(err), "err");
    }
  }, 60);
}

/* ───────────────────────────── Keys & Wheel ───────────────────────────── */

const SYSTEM_LABELS = {
  volume_up: "Volume Up",
  volume_down: "Volume Down",
  mute: "Mute Audio",
  mic_mute: "Mute Microphone",
  play_pause: "Play / Pause",
  stop: "Stop Media",
  next_track: "Next Track",
  prev_track: "Previous Track",
  screen_brightness_up: "Screen Brightness Up",
  screen_brightness_down: "Screen Brightness Down",
  lock_screen: "Lock Screen",
  sleep: "Sleep",
  screenshot: "Screenshot",
  calculator: "Calculator",
  file_manager: "File Manager",
  mail: "Mail",
  search: "Search",
  browser_home: "Browser Home",
  browser_back: "Browser Back",
  browser_forward: "Browser Forward",
  browser_refresh: "Browser Refresh",
  toggle_win_lock: "Toggle Win-Lock",
  cycle_wheel_mode: "Cycle Control Wheel",
  toggle_lighting: "Toggle Lighting",
};

const WHEEL_ACTION_PRESETS = [
  { key: "volume_up", label: "Volume Up", action: { type: "system", action: "volume_up" } },
  { key: "volume_down", label: "Volume Down", action: { type: "system", action: "volume_down" } },
  { key: "bright_up", label: "Keyboard Brightness +10%", action: { type: "brightness_step", delta: 10 } },
  { key: "bright_down", label: "Keyboard Brightness -10%", action: { type: "brightness_step", delta: -10 } },
  { key: "scroll_up", label: "Scroll Up", action: { type: "mouse_scroll", delta: 1 } },
  { key: "scroll_down", label: "Scroll Down", action: { type: "mouse_scroll", delta: -1 } },
  { key: "next_track", label: "Next Track", action: { type: "system", action: "next_track" } },
  { key: "prev_track", label: "Previous Track", action: { type: "system", action: "prev_track" } },
  { key: "zoom_in", label: "Zoom In (Ctrl+=)", action: { type: "combo", codes: [29, 13] } },
  { key: "zoom_out", label: "Zoom Out (Ctrl+-)", action: { type: "combo", codes: [29, 12] } },
  { key: "app_next", label: "Next App (Alt+Tab)", action: { type: "combo", codes: [56, 15] } },
  { key: "app_prev", label: "Prev App (Alt+Shift+Tab)", action: { type: "combo", codes: [56, 42, 15] } },
  { key: "screen_up", label: "Screen Brightness Up", action: { type: "system", action: "screen_brightness_up" } },
  { key: "screen_down", label: "Screen Brightness Down", action: { type: "system", action: "screen_brightness_down" } },
  { key: "tab_next", label: "Next Tab (Ctrl+Tab)", action: { type: "combo", codes: [29, 15] } },
  { key: "tab_prev", label: "Prev Tab (Ctrl+Shift+Tab)", action: { type: "combo", codes: [29, 42, 15] } },
  { key: "bracket_right", label: "Brush Larger (])", action: { type: "key", code: 27 } },
  { key: "bracket_left", label: "Brush Smaller ([)", action: { type: "key", code: 26 } },
  { key: "right_arrow", label: "Arrow Right", action: { type: "key", code: 106 } },
  { key: "left_arrow", label: "Arrow Left", action: { type: "key", code: 105 } },
  { key: "cycle_profile", label: "Cycle Profiles", action: { type: "cycle_profile" } },
  { key: "disabled", label: "Disabled", action: { type: "disabled" } },
];

function presetKeyForAction(action) {
  const j = JSON.stringify(action);
  const found = WHEEL_ACTION_PRESETS.find((p) => JSON.stringify(p.action) === j);
  return found ? found.key : "disabled";
}

function rgbToHex(rgb) {
  if (!Array.isArray(rgb) || rgb.length < 3) return "#00d2ff";
  return "#" + rgb.slice(0, 3).map((v) => Math.max(0, Math.min(255, Number(v) || 0)).toString(16).padStart(2, "0")).join("");
}

function formatAction(action) {
  if (!action || action.type === "default") return "Default";
  switch (action.type) {
    case "disabled": return "Disabled";
    case "system": return SYSTEM_LABELS[action.action] || action.action;
    case "cycle_profile": return "Cycle profiles";
    case "switch_profile": return `Profile: ${action.name}`;
    case "brightness_step": return `Brightness ${action.delta >= 0 ? "+" : ""}${action.delta}%`;
    case "text": return `Type: ${action.text}`;
    case "command": return `Run: ${action.command}`;
    case "mouse_scroll": return action.delta >= 0 ? "Scroll Up" : "Scroll Down";
    case "mouse_button":
      return { 272: "Left click", 273: "Right click", 274: "Middle click", 275: "Mouse Back", 276: "Mouse Forward" }[action.button] || `Mouse #${action.button}`;
    case "key": return `Key #${action.code}`;
    case "combo": return `Combo (${(action.codes || []).map((c) => `#${c}`).join("+")})`;
    case "macro": return `Macro (${(action.steps || []).length} steps)`;
    default: return action.type;
  }
}

function isRemappableKey(k) {
  if (!k) return false;
  if (k.zone === "edge" || k.zone === "logo") return false;
  if (k.zone === "wheel" && k.id !== "ctrlwheelb") return false;
  return true;
}

function buildKeysKeyboard() {
  renderKeymapGrid($("keys-keyboard"), state.keymap, {
    dataAttr: "bindKey",
    extraClasses: (k) => {
      if (!isRemappableKey(k)) return " non-bindable";
      const bound = state.bindings[k.id] ? " bound" : "";
      const sel = k.id === state.selectedBindKey ? " selected" : "";
      return `${bound}${sel}`;
    },
  });
}

function updateBindFormVisibility() {
  const kind = $("bind-action-type").value;
  $("bind-row-system").classList.toggle("hidden", kind !== "system");
  $("bind-row-key").classList.toggle("hidden", kind !== "key");
  $("bind-row-text").classList.toggle("hidden", kind !== "text");
  $("bind-row-command").classList.toggle("hidden", kind !== "command");
  $("bind-row-mouse").classList.toggle("hidden", kind !== "mouse_button");
  $("bind-row-scroll").classList.toggle("hidden", kind !== "mouse_scroll");
  $("bind-row-macro").classList.toggle("hidden", kind !== "macro");
  $("bind-row-profile").classList.toggle("hidden", kind !== "switch_profile");
  $("bind-row-brightness").classList.toggle("hidden", kind !== "brightness_step");
}

function loadBindEditor(keyId) {
  state.selectedBindKey = keyId;
  $("bind-selected-pill").textContent = keyId.toUpperCase();
  document.querySelectorAll("#bind-key-pills .chip").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.bindKey === keyId);
  });
  document.querySelectorAll("#keys-keyboard .key").forEach((el) => {
    el.classList.toggle("selected", el.dataset.bindKey === keyId);
  });

  const sel = $("bind-profile-select");
  sel.innerHTML = state.profiles.length
    ? state.profiles.map((p) => `<option value="${escapeHtml(p.name)}">${escapeHtml(p.name)}</option>`).join("")
    : '<option value="">(no saved profiles)</option>';

  const action = state.bindings[keyId];
  if (!action || action.type === "default") {
    $("bind-action-type").value = "default";
    state.capturedCodes = [];
    state.macroSteps = [];
  } else if (action.type === "system") {
    $("bind-action-type").value = "system";
    $("bind-system-select").value = action.action || "volume_up";
  } else if (action.type === "mouse_scroll") {
    $("bind-action-type").value = "mouse_scroll";
    $("bind-scroll-select").value = action.delta < 0 ? "-1" : "1";
  } else if (action.type === "key") {
    $("bind-action-type").value = "key";
    state.capturedCodes = [action.code];
  } else if (action.type === "combo") {
    $("bind-action-type").value = "key";
    state.capturedCodes = [...(action.codes || [])];
  } else if (action.type === "macro") {
    $("bind-action-type").value = "macro";
    state.macroSteps = [...(action.steps || [])];
  } else if (action.type === "switch_profile") {
    $("bind-action-type").value = "switch_profile";
    sel.value = action.name;
  } else if (action.type === "brightness_step") {
    $("bind-action-type").value = "brightness_step";
    $("bind-brightness-delta").value = String(action.delta ?? 10);
  } else if (action.type === "text") {
    $("bind-action-type").value = "text";
    $("bind-text-input").value = action.text || "";
  } else if (action.type === "command") {
    $("bind-action-type").value = "command";
    $("bind-command-input").value = action.command || "";
  } else if (action.type === "mouse_button") {
    $("bind-action-type").value = "mouse_button";
    $("bind-mouse-select").value = String(action.button ?? 272);
  } else {
    $("bind-action-type").value = action.type;
  }
  $("bind-capture-preview").textContent = state.capturedCodes.length
    ? state.capturedCodes.map((c) => `#${c}`).join(" + ")
    : "None";
  $("macro-summary").textContent = `${state.macroSteps.length} steps`;
  document.querySelectorAll("#quick-actions-grid .qa-tile").forEach((tile) => {
    tile.classList.toggle(
      "active",
      Boolean(action && action.type === "system" && action.action === tile.dataset.sys)
    );
  });
  updateBindFormVisibility();
}

function renderWheelProfiles() {
  const list = $("wheel-profiles-list");
  if (!list) return;
  const active = state.wheelProfiles.find((p) => p.id === state.wheelMode) || state.wheelProfiles[0];
  $("wheel-current").textContent = active ? active.name : (WHEEL_LABELS[state.wheelMode] || state.wheelMode);
  list.innerHTML = state.wheelProfiles
    .map(
      (p, i) => `
      <div class="wheel-row ${p.id === state.wheelMode ? "active" : ""}" data-idx="${i}">
        <label class="toggle-switch" title="Include in wheel button cycle">
          <input type="checkbox" data-role="wheel-enable" ${p.enabled ? "checked" : ""} />
          <span class="toggle-track"></span>
        </label>
        <span class="wheel-dot" style="background:${rgbToHex(p.color)}"></span>
        <button class="wheel-name-btn" data-role="wheel-activate" type="button">
          <strong>${escapeHtml(p.name)}</strong>
          <span class="hint">${escapeHtml(formatAction(p.ccw))} / ${escapeHtml(formatAction(p.cw))}</span>
        </button>
        <button class="btn ghost sm" data-role="wheel-edit" type="button">Edit</button>
      </div>`
    )
    .join("");
}

function openWheelEditor(idx) {
  state.editingWheelIdx = idx;
  const editor = $("wheel-editor");
  const p = state.wheelProfiles[idx];
  if (!p) {
    editor.classList.add("hidden");
    return;
  }
  const opts = WHEEL_ACTION_PRESETS.map(
    (pr) => `<option value="${pr.key}">${escapeHtml(pr.label)}</option>`
  ).join("");
  $("wheel-edit-cw").innerHTML = opts;
  $("wheel-edit-ccw").innerHTML = opts;
  $("wheel-edit-name").value = p.name;
  $("wheel-edit-color").value = rgbToHex(p.color);
  $("wheel-edit-cw").value = presetKeyForAction(p.cw);
  $("wheel-edit-ccw").value = presetKeyForAction(p.ccw);
  $("wheel-delete-btn").classList.toggle("hidden", state.wheelProfiles.length <= 1);
  editor.classList.remove("hidden");
}

async function persistWheelProfiles(msg = "Wheel profiles saved") {
  try {
    await invoke("save_wheel_profiles", {
      profilesJson: JSON.stringify(state.wheelProfiles),
      activeId: state.wheelMode,
    });
    renderWheelProfiles();
    toast(msg, "ok");
  } catch (err) {
    toast(String(err), "err");
  }
}

function renderBindings() {
  renderWheelProfiles();
  buildKeysKeyboard();

  document.querySelectorAll("#bind-key-pills .chip").forEach((btn) => {
    const has = Boolean(state.bindings[btn.dataset.bindKey]);
    btn.classList.toggle("has-binding", has);
  });

  const list = $("bindings-list");
  const entries = Object.entries(state.bindings);
  if (!entries.length) {
    list.innerHTML = '<div class="device-row"><div class="device-row-main"><span class="hint">No custom bindings yet — built-in defaults are active.</span></div></div>';
    return;
  }
  list.innerHTML = entries
    .map(
      ([k, action]) => `
      <div class="device-row" data-key="${escapeHtml(k)}" style="cursor:pointer">
        <div class="device-row-main">
          <span class="tag protocol">${escapeHtml(k.toUpperCase())}</span>
          <span class="name">${escapeHtml(formatAction(action))}</span>
        </div>
        <button class="icon-btn danger" data-role="clear-binding" title="Remove binding" aria-label="Remove binding">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </button>
      </div>`
    )
    .join("");
}

async function refreshBindings() {
  try {
    const raw = await invoke("get_bindings");
    const parsed = raw ? JSON.parse(raw) : {};
    state.bindings = parsed.bindings || {};
    state.wheelMode = parsed.active_wheel || parsed.wheel_mode || "volume";
    state.wheelProfiles = Array.isArray(parsed.wheel_profiles) ? parsed.wheel_profiles : [];
    renderBindings();
    loadBindEditor(state.selectedBindKey);
  } catch {
    // Keep existing bindings state if daemon is offline.
  }
}

async function setWheelMode(mode) {
  try {
    await invoke("set_wheel_mode", { mode });
    state.wheelMode = mode;
    renderBindings();
    toast(`Wheel mode: ${WHEEL_LABELS[mode] || mode}`, "ok");
  } catch (err) {
    toast(String(err), "err");
  }
}

async function saveCurrentBinding() {
  const keyId = state.selectedBindKey;
  const kind = $("bind-action-type").value;
  if (kind === "default") {
    try {
      await invoke("clear_binding", { keyId });
      delete state.bindings[keyId];
      renderBindings();
      toast(`Reset ${keyId.toUpperCase()} to default`, "ok");
    } catch (err) {
      toast(String(err), "err");
    }
    return;
  }
  let action;
  if (kind === "disabled") {
    action = { type: "disabled" };
  } else if (kind === "system") {
    action = { type: "system", action: $("bind-system-select").value };
  } else if (kind === "mouse_scroll") {
    action = { type: "mouse_scroll", delta: Number($("bind-scroll-select").value) || 1 };
  } else if (kind === "cycle_profile") {
    action = { type: "cycle_profile" };
  } else if (kind === "switch_profile") {
    const name = $("bind-profile-select").value;
    if (!name) return toast("Save a profile first", "err");
    action = { type: "switch_profile", name };
  } else if (kind === "brightness_step") {
    action = { type: "brightness_step", delta: Number($("bind-brightness-delta").value) || 10 };
  } else if (kind === "text") {
    const text = $("bind-text-input").value;
    if (!text) return toast("Enter text to type", "err");
    action = { type: "text", text };
  } else if (kind === "command") {
    const command = $("bind-command-input").value.trim();
    if (!command) return toast("Enter a command to run", "err");
    action = { type: "command", command };
  } else if (kind === "mouse_button") {
    action = { type: "mouse_button", button: Number($("bind-mouse-select").value) || 272 };
  } else if (kind === "key") {
    if (!state.capturedCodes.length) return toast("Capture a key or shortcut first", "err");
    action = state.capturedCodes.length === 1
      ? { type: "key", code: state.capturedCodes[0] }
      : { type: "combo", codes: [...state.capturedCodes] };
  } else if (kind === "macro") {
    if (!state.macroSteps.length) return toast("Record macro steps first", "err");
    action = { type: "macro", steps: [...state.macroSteps] };
  }
  try {
    await invoke("set_binding", { keyId, actionJson: JSON.stringify(action) });
    state.bindings[keyId] = action;
    renderBindings();
    toast(`Saved binding for ${keyId.toUpperCase()}`, "ok");
  } catch (err) {
    toast(String(err), "err");
  }
}

function schedulePerKeyApply() {
  state.effectId = "perkey";
  state.composite = false;
  clearTimeout(perKeyTimer);
  perKeyTimer = setTimeout(() => applyEffect(buildPerKeySpec(), { silent: true, syncTune: false }), 120);
}

function selectZone(zone) {
  if (zone === "none") {
    state.selectedKeys.clear();
  } else if (zone === "all") {
    state.selectedKeys = new Set(keyEls.map((el) => el.dataset.keyId));
  } else {
    state.selectedKeys = new Set(
      keyEls.filter((el) => el.dataset.zone === zone).map((el) => el.dataset.keyId)
    );
  }
  updateSelectionUI();
}

function paintKeys(ids, color) {
  ids.forEach((id) => {
    if (color) state.perKeyColors.set(id, color.toLowerCase());
    else state.perKeyColors.delete(id);
  });
  paintKeyboard();
  updateCurrentUI();
  schedulePerKeyApply();
}

/* ───────────────────────────── Layers ───────────────────────────── */

const LAYER_SCOPES = [
  { id: "", label: "All keys" },
  { id: "__selected__", label: "Selected keys" },
  { id: "@wasd", label: "WASD" },
  { id: "@arrows", label: "Arrows" },
  { id: "@function", label: "F-Keys" },
  { id: "@numpad", label: "Numpad" },
  { id: "@macro", label: "G-Keys" },
  { id: "@edge", label: "LightEdge" },
  { id: "@logo", label: "Logo" },
];

const BLEND_MODES = [
  { id: "normal", label: "Normal" },
  { id: "add", label: "Add" },
  { id: "multiply", label: "Multiply" },
  { id: "screen", label: "Screen" },
];

function layerSpec(layer) {
  const fx = EFFECT_MAP[layer.kind] || EFFECT_MAP.rainbow;
  const base = buildSpecFrom(fx, layer.color1, layer.color2, fx.speed ?? 0);
  const blend = layer.blend && layer.blend !== "normal" ? `~${layer.blend}` : "";
  const head = `${base}@${Math.round(layer.opacity)}${blend}`;
  if (!layer.mask) return head;
  return `${head}|${layer.mask}`;
}

function renderLayers() {
  const list = $("layers-list");
  const empty = $("empty-layers");
  const has = state.layers.length > 0;
  empty.classList.toggle("hidden", has);
  $("apply-layers").disabled = !has;
  $("clear-layers").disabled = !has;

  list.innerHTML = state.layers
    .map((layer, i) => {
      const fx = EFFECT_MAP[layer.kind] || EFFECT_MAP.rainbow;
      const options = LAYER_EFFECTS.map(
        (o) => `<option value="${o.id}" ${o.id === layer.kind ? "selected" : ""}>${o.label}</option>`
      ).join("");
      const maskVal = layer.mask || "";
      const hasCustomMask = maskVal && !LAYER_SCOPES.some((s) => s.id === maskVal);
      const scopeOptions = [
        ...LAYER_SCOPES.map(
          (s) => `<option value="${s.id}" ${s.id === maskVal ? "selected" : ""}>${s.label}</option>`
        ),
        ...(hasCustomMask
          ? `<option value="${escapeHtml(maskVal)}" selected>Custom (${maskVal.split("+").length} keys)</option>`
          : ""),
      ].join("");
      const blendOptions = BLEND_MODES.map(
        (b) => `<option value="${b.id}" ${b.id === (layer.blend || "normal") ? "selected" : ""}>${b.label}</option>`
      ).join("");
      const color2 = fx.uses.includes("c2")
        ? `<input type="color" data-role="c2" value="${layer.color2}" title="Secondary color" />`
        : "";
      const pct = ((layer.opacity - 5) / 95) * 100;
      return `
        <div class="layer-row" data-index="${i}">
          <div class="layer-top">
            <span class="layer-index">${i + 1}</span>
            <select data-role="kind" aria-label="Layer effect">${options}</select>
            <select data-role="blend" class="layer-mask" aria-label="Blend mode">${blendOptions}</select>
            <select data-role="mask" class="layer-mask" aria-label="Layer scope">${scopeOptions}</select>
            <button class="icon-btn danger" data-role="remove" title="Remove layer" aria-label="Remove layer">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
            </button>
          </div>
          <div class="layer-colors">
            <input type="color" data-role="c1" value="${layer.color1}" title="Primary color" />
            ${color2}
            <div class="layer-opacity">
              <input type="range" data-role="opacity" min="5" max="100" step="5" value="${layer.opacity}" style="--pct:${pct}%" aria-label="Layer opacity" />
              <output>${Math.round(layer.opacity)}%</output>
            </div>
          </div>
        </div>`;
    })
    .join("");
}

function addLayer() {
  const current = !EFFECT_MAP[state.effectId] || state.effectId === "off" ? "rainbow" : state.effectId;
  state.layers.push({
    kind: current,
    color1: state.color1,
    color2: state.color2,
    opacity: 100,
    blend: "normal",
    mask: "",
  });
  renderLayers();
}

/* ───────────────────────────── Profiles ───────────────────────────── */

function swatchFor(effect) {
  const parsed = parseSpec(effect);
  if (!parsed) return "linear-gradient(115deg, #4f8cff, #8a6bff 55%, #ff4d8d)";
  if (parsed.effectId === "perkey") {
    const colors = [...new Set((parsed.perKeyColors ? [...parsed.perKeyColors.values()] : []))].slice(0, 5);
    if (!colors.length) return "repeating-linear-gradient(135deg, #11151c 0 10px, #0b0e14 10px 20px)";
    if (colors.length === 1) return colors[0];
    return `linear-gradient(120deg, ${colors.join(", ")})`;
  }
  const fx = EFFECT_MAP[parsed.effectId] || EFFECT_MAP.off;
  const c1 = parsed.color1 || state.color1;
  const c2 = parsed.color2 || state.color2;
  switch (fx.kind) {
    case "off":
      return "repeating-linear-gradient(135deg, #11151c 0 10px, #0b0e14 10px 20px)";
    case "rainbow":
      return "linear-gradient(90deg, #ff4d4d, #ffb84d, #4dff88, #4dc3ff, #8a6bff, #ff4dbb)";
    case "gradient":
    case "visor":
    case "reactive":
      return `linear-gradient(120deg, ${c1}, ${c2})`;
    case "thermal":
      return "linear-gradient(90deg, #2f7dff, #2fe08a 36%, #ffd23f 66%, #ff4d4d)";
    case "load":
      return "linear-gradient(90deg, #2fe08a, #ffd23f 52%, #ff4d4d)";
    default:
      return `radial-gradient(circle at 28% 50%, ${c1}, rgba(0,0,0,0) 68%), linear-gradient(120deg, ${c1}, #10141b)`;
  }
}

function renderProfiles() {
  const list = $("profiles-list");
  const empty = $("profiles-empty");
  const count = state.profiles.length;
  $("profile-count").textContent = count ? `${count} saved` : "";
  empty.classList.toggle("hidden", count > 0);
  list.innerHTML = state.profiles
    .map((p, i) => {
      const level = Math.max(0, Math.min(3, Number(p.brightness) || 0));
      const dots = [0, 1, 2, 3]
        .map((n) => `<i class="${n < level ? "on" : ""}"></i>`)
        .join("");
      return `
        <div class="profile-card card" data-index="${i}">
          <div class="profile-swatch" style="background: ${swatchFor(p.effect)}"></div>
          <div class="profile-body">
            <h3 class="profile-name">${escapeHtml(p.name)}</h3>
            <span class="profile-effect" title="${escapeHtml(p.effect)}">${escapeHtml(humanEffectSummary(p.effect))}</span>
            <input class="profile-app-input" type="text" data-role="app-match" value="${escapeHtml(p.appMatch || "")}" placeholder="Auto-switch apps (e.g. cs2, code)" title="Comma-separated process names" />
          </div>
          <div class="profile-foot">
            <div class="brightness-dots" title="Brightness">${dots}<span>${BRIGHT_NAMES[level]}</span></div>
            <div class="profile-actions">
              <button class="btn primary sm" data-action="apply">Apply</button>
              <button class="icon-btn" data-action="export" title="Export profile JSON" aria-label="Export profile JSON">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M12 3v12M7 10l5 5 5-5M5 19h14" />
                </svg>
              </button>
              <button class="icon-btn danger" data-action="delete" title="Delete profile" aria-label="Delete profile">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M4 7h16M9 7V4h6v3M6.5 7l1 13h9l1-13M10 11v5M14 11v5" />
                </svg>
              </button>
            </div>
          </div>
        </div>`;
    })
    .join("");
}

async function refreshProfiles() {
  try {
    const [list, rules] = await Promise.all([
      invoke("list_profiles"),
      invoke("list_profile_rules").catch(() => []),
    ]);
    const ruleMap = new Map(rules || []);
    state.profiles = (list || []).map((p) => ({
      name: p.name,
      effect: p.effect,
      brightness: Number(p.brightness),
      appMatch: ruleMap.get(p.name) || "",
    }));
    renderProfiles();
  } catch (err) {
    setStatus("Daemon offline", "err");
  }
}

function exportProfile(profile) {
  const payload = {
    name: profile.name,
    effect: profile.effect,
    brightness: Number(profile.brightness),
  };
  if (profile.appMatch) payload.app_match = profile.appMatch;
  const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  const safe = (profile.name || "profile").toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-|-$/g, "") || "profile";
  a.href = url;
  a.download = `${safe}.ckb-rust.json`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
  toast(`Exported “${profile.name}”`, "ok");
}

async function saveProfile() {
  const input = $("profile-name");
  const name = input.value.trim();
  if (!name) {
    input.focus();
    toast("Enter a profile name first", "err");
    return;
  }
  try {
    const spec = state.current || "off";
    await invoke("save_profile", { name, spec, brightness: Number(state.brightness) });
    input.value = "";
    await refreshProfiles();
    setStatus("Connected", "ok");
    toast(`Saved profile “${name}”`, "ok");
  } catch (err) {
    setStatus("Daemon error", "err");
    toast(String(err), "err");
  }
}

async function applyProfile(profile) {
  clearTimeout(applyTimer);
  applySeq++;
  try {
    const effect = await invoke("apply_profile", { name: profile.name });
    state.current = effect || "off";
    state.composite = !syncFromSpec(state.current);
    state.brightness = Number(profile.brightness);
    renderLighting();
    setStatus("Connected", "ok");
    toast(`Applied “${profile.name}”`, "ok");
  } catch (err) {
    setStatus("Daemon error", "err");
    toast(String(err), "err");
  }
}

async function deleteProfile(profile) {
  try {
    await invoke("delete_profile", { name: profile.name });
    await refreshProfiles();
    toast(`Deleted “${profile.name}”`, "ok");
  } catch (err) {
    setStatus("Daemon error", "err");
    toast(String(err), "err");
  }
}

/* ───────────────────────────── Devices ───────────────────────────── */

function deviceIcon() {
  return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
    <rect x="2.5" y="5" width="19" height="14" rx="3" />
    <path d="M6.5 9.5h1M10 9.5h1M13.5 9.5h1M17 9.5h.5M6.5 13h1M10 13h1M13.5 13h1M17 13h.5M8 16h8" />
  </svg>`;
}

async function refreshMousePerf() {
  try {
    const [stage, x, y] = await invoke("get_dpi");
    document.querySelectorAll("#dpi-stages .seg-btn").forEach((b) => {
      b.classList.toggle("active", Number(b.dataset.stage) === Number(stage));
    });
    const sx = $("dpi-x-slider");
    const sy = $("dpi-y-slider");
    if (sx) {
      sx.value = x;
      updateRangeFill(sx);
    }
    if (sy) {
      sy.value = y;
      updateRangeFill(sy);
    }
    if ($("dpi-x-value")) $("dpi-x-value").textContent = String(x);
    if ($("dpi-y-value")) $("dpi-y-value").textContent = String(y);
    if ($("dpi-current")) $("dpi-current").textContent = x === y ? `${x} DPI` : `${x}×${y} DPI`;
  } catch { /* ignore when device lacks DPI */ }
  try {
    const on = Boolean(await invoke("get_angle_snap"));
    const cb = $("anglesnap-checkbox");
    if (cb) cb.checked = on;
    if ($("anglesnap-label")) $("anglesnap-label").textContent = on ? "On" : "Off";
  } catch { /* ignore */ }
}

function renderDevices() {
  const list = $("device-list");
  const syncToggle = $("sync-all-toggle");
  if (syncToggle) {
    syncToggle.classList.toggle("hidden", state.devices.length <= 1);
    if (state.devices.length > 1) {
      invoke("get_sync_all")
        .then((on) => {
          const cb = $("sync-all-checkbox");
          if (cb) cb.checked = Boolean(on);
        })
        .catch(() => {});
    }
  }
  const primary = state.devices[0];
  const mouseCard = $("mouse-perf-card");
  if (mouseCard) {
    const activeDev = state.devices.find((d) => d.id === state.activeDeviceId) || primary;
    const isMouse = Boolean(activeDev && (activeDev.capabilities || []).includes("dpi"));
    mouseCard.classList.toggle("hidden", !isMouse);
    if (isMouse) {
      refreshMousePerf();
    }
  }
  if (primary) {
    $("dev-name").textContent = primary.name;
    $("dev-id").textContent = primary.id;
    $("dev-protocol").textContent = primary.protocol.toUpperCase() + " protocol";
    $("side-device-name").textContent = primary.name;
    $("side-device-id").textContent = primary.id;
  } else {
    $("dev-name").textContent = "No supported device detected";
    $("dev-id").textContent = "—";
    $("dev-protocol").textContent = "—";
    $("side-device-name").textContent = "No device";
    $("side-device-id").textContent = "none attached";
  }

  if (!state.devices.length) {
    list.innerHTML = '<div class="device-row"><div class="device-row-main"><span class="name">No supported Corsair devices attached</span></div></div>';
    return;
  }
  list.innerHTML = state.devices
    .map(
      (d) => `
        <div class="device-row ${d.id === state.activeDeviceId ? "active" : ""}" data-device-id="${escapeHtml(d.id)}" style="cursor:pointer">
          <div class="device-row-main">
            <div class="device-row-icon">${deviceIcon()}</div>
            <div>
              <div class="name">${escapeHtml(d.name)}</div>
              <div class="id">${escapeHtml(d.id)}</div>
            </div>
          </div>
          <div class="tags">
            <span class="tag protocol">${escapeHtml(d.protocol)}</span>
            ${d.capabilities.map((c) => `<span class="tag">${escapeHtml(c.replace(/_/g, " "))}</span>`).join("")}
          </div>
        </div>`
    )
    .join("");
}

async function refreshDevices() {
  const [devices, activeId] = await Promise.all([
    invoke("devices"),
    invoke("active_device").catch(() => ""),
  ]);
  state.devices = devices || [];
  state.activeDeviceId = activeId || (state.devices[0]?.id ?? "");
  renderDevices();
}

async function refreshDetails(opts = {}) {
  try {
    const details = await invoke("device_details");
    state.details = details;
    $("stat-fw").textContent = details.appVersion || "—";
    $("stat-bld").textContent = details.bootloader || "—";
    const hz = Number(details.pollRateHz) || 0;
    $("poll-current").textContent = hz ? `${hz} Hz` : "—";
    $("poll-current").classList.toggle("accent", hz > 0);
    document.querySelectorAll("#poll-rates .seg-btn").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.hz) === hz);
    });
    try {
      const [bat] = await invoke("battery_status");
      const card = $("stat-battery-card");
      if (card) {
        card.classList.toggle("hidden", !bat);
        if (bat) $("stat-battery").textContent = `${bat}%`;
      }
    } catch { /* wired devices ignore battery */ }
    try {
      const locked = Boolean(await invoke("get_win_lock"));
      setWinLockUI(locked);
    } catch { /* ignore when offline */ }
  } catch (err) {
    state.details = null;
    $("stat-fw").textContent = "—";
    $("stat-bld").textContent = "—";
    $("poll-current").textContent = "—";
    if (opts.toast) toast(String(err), "err");
  }
}

async function setPollRate(hz) {
  try {
    await invoke("set_poll_rate", { hz });
    if (state.details) {
      state.details.pollRateHz = hz;
      state.details.pollRateIndex = { 125: 1, 250: 2, 500: 3, 1000: 4, 2000: 5, 4000: 6, 8000: 7 }[hz] || 0;
    }
    $("poll-current").textContent = `${hz} Hz`;
    $("poll-current").classList.add("accent");
    document.querySelectorAll("#poll-rates .seg-btn").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.hz) === hz);
    });
    try {
      const [bat] = await invoke("battery_status");
      const card = $("stat-battery-card");
      if (card) {
        card.classList.toggle("hidden", !bat);
        if (bat) $("stat-battery").textContent = `${bat}%`;
      }
    } catch { /* wired devices ignore battery */ }
    try {
      const locked = Boolean(await invoke("get_win_lock"));
      setWinLockUI(locked);
    } catch { /* ignore when offline */ }
    setStatus("Connected", "ok");
    toast(`Polling rate set to ${hz} Hz`, "ok");
  } catch (err) {
    setStatus("Daemon error", "err");
    toast(String(err), "err");
  }
}

/* ───────────────────────────── Sync / navigation ───────────────────────────── */

async function refreshCurrentOnly() {
  try {
    const [current, pct] = await Promise.all([
      invoke("current_effect"),
      invoke("current_brightness_percent"),
    ]);
    state.current = current || "off";
    state.composite = !syncFromSpec(state.current);
    state.brightnessPct = Number(pct);
    renderLighting();
    setStatus("Connected", "ok");
  } catch (err) {
    setStatus("Daemon offline", "err");
  }
}

async function loadKeymap() {
  try {
    const raw = await invoke("keymap");
    if (raw) {
      state.keymap = JSON.parse(raw);
      buildKeyboard();
      paintKeyboard();
    }
  } catch {
    // Keep fallback generic keyboard layout if unavailable.
  }
}

async function refreshAll(showFeedback = false) {
  try {
    await refreshDevices();
    const [current, pct] = await Promise.all([
      invoke("current_effect"),
      invoke("current_brightness_percent"),
    ]);
    await loadKeymap();
    state.current = current || "off";
    state.composite = !syncFromSpec(state.current);
    state.brightnessPct = Number(pct);
    renderLighting();
    setStatus("Connected", "ok");
  } catch (err) {
    setStatus("Daemon offline", "err");
    $("side-device-name").textContent = "No device";
    $("side-device-id").textContent = "daemon unreachable";
  }
  await Promise.allSettled([refreshProfiles(), refreshDetails(), refreshBindings()]);
  if (showFeedback) toast("Refreshed", "ok");
}

function showPage(name) {
  if (!PAGES[name]) return;
  document.querySelectorAll(".nav").forEach((b) => b.classList.toggle("active", b.dataset.section === name));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === `section-${name}`));
  $("page-title").textContent = PAGES[name][0];
  $("page-subtitle").textContent = PAGES[name][1];
  if (name === "keys") refreshBindings();
  if (name === "profiles") refreshProfiles();
  if (name === "device") refreshDetails();
}

/* ───────────────────────────── Events ───────────────────────────── */

function bindEvents() {
  document.querySelectorAll(".nav").forEach((btn) =>
    btn.addEventListener("click", () => showPage(btn.dataset.section))
  );

  $("refresh-btn").addEventListener("click", () => refreshAll(true));
  $("refresh-devices").addEventListener("click", async () => {
    try {
      await refreshDevices();
      await refreshDetails({ toast: true });
    } catch (err) {
      toast(String(err), "err");
    }
  });

  /* Lighting mode toggle (Effects | Per-Key) */
  $("lighting-mode-toggle").addEventListener("click", (ev) => {
    const btn = ev.target.closest(".seg-btn");
    if (btn) setLightingMode(btn.dataset.mode);
  });

  /* Zone quick-select chips */
  $("zone-chips").addEventListener("click", (ev) => {
    const btn = ev.target.closest("[data-zone]");
    if (btn) selectZone(btn.dataset.zone);
  });

  /* Per-Key paint toolbar */
  $("paint-color").addEventListener("input", (ev) => {
    state.paintColor = ev.target.value;
  });
  $("paint-swatches").addEventListener("click", (ev) => {
    const btn = ev.target.closest("[data-color]");
    if (!btn) return;
    state.paintColor = btn.dataset.color;
    $("paint-color").value = state.paintColor;
  });
  $("brush-toggle").addEventListener("click", () => {
    state.brush = !state.brush;
    const btn = $("brush-toggle");
    btn.textContent = state.brush ? "Brush: On" : "Brush: Off";
    btn.classList.toggle("active", state.brush);
  });
  $("paint-fill").addEventListener("click", () => {
    if (!state.selectedKeys.size) {
      toast("Select keys on the keyboard first", "err");
      return;
    }
    paintKeys([...state.selectedKeys], state.paintColor);
  });
  $("paint-erase").addEventListener("click", () => {
    if (!state.selectedKeys.size) {
      toast("Select keys on the keyboard first", "err");
      return;
    }
    paintKeys([...state.selectedKeys], null);
  });
  $("paint-clear").addEventListener("click", () => {
    state.perKeyColors.clear();
    paintKeyboard();
    updateCurrentUI();
    schedulePerKeyApply();
    toast("Cleared per-key colors", "ok");
  });

  /* Interactive keyboard canvas: click, shift/ctrl toggle, brush paint, marquee drag */
  const kbWrap = $("keyboard-wrap");
  const marquee = $("marquee");
  kbWrap.addEventListener("mousedown", (ev) => {
    if (ev.button !== 0) return;
    const keyEl = ev.target.closest(".key");
    if (state.lightingMode === "perkey" && state.brush && keyEl) {
      ev.preventDefault();
      dragState = { mode: "brush", painted: new Set([keyEl.dataset.keyId]) };
      paintKeys([keyEl.dataset.keyId], state.paintColor);
      return;
    }
    const rect = kbWrap.getBoundingClientRect();
    dragState = {
      mode: "marquee",
      startX: ev.clientX - rect.left,
      startY: ev.clientY - rect.top,
      additive: ev.shiftKey || ev.ctrlKey || ev.metaKey,
      moved: false,
      hitKey: keyEl ? keyEl.dataset.keyId : null,
      baseSelection: new Set(state.selectedKeys),
    };
  });
  window.addEventListener("mousemove", (ev) => {
    if (!dragState) return;
    if (dragState.mode === "brush") {
      const el = document.elementFromPoint(ev.clientX, ev.clientY)?.closest?.(".key");
      const id = el?.dataset?.keyId;
      if (id && !dragState.painted.has(id)) {
        dragState.painted.add(id);
        paintKeys([id], state.paintColor);
      }
      return;
    }
    const rect = kbWrap.getBoundingClientRect();
    const curX = ev.clientX - rect.left;
    const curY = ev.clientY - rect.top;
    const dx = curX - dragState.startX;
    const dy = curY - dragState.startY;
    if (!dragState.moved && Math.hypot(dx, dy) < 6) return;
    dragState.moved = true;
    const x1 = Math.min(dragState.startX, curX);
    const y1 = Math.min(dragState.startY, curY);
    const x2 = Math.max(dragState.startX, curX);
    const y2 = Math.max(dragState.startY, curY);
    marquee.style.left = `${x1}px`;
    marquee.style.top = `${y1}px`;
    marquee.style.width = `${x2 - x1}px`;
    marquee.style.height = `${y2 - y1}px`;
    marquee.classList.remove("hidden");

    const next = dragState.additive ? new Set(dragState.baseSelection) : new Set();
    keyEls.forEach((el) => {
      const kr = el.getBoundingClientRect();
      const kx1 = kr.left - rect.left;
      const ky1 = kr.top - rect.top;
      const kx2 = kx1 + kr.width;
      const ky2 = ky1 + kr.height;
      if (kx2 >= x1 && kx1 <= x2 && ky2 >= y1 && ky1 <= y2) {
        next.add(el.dataset.keyId);
      }
    });
    state.selectedKeys = next;
    updateSelectionUI();
  });
  window.addEventListener("mouseup", () => {
    if (!dragState) return;
    if (dragState.mode === "marquee") {
      marquee.classList.add("hidden");
      if (!dragState.moved && dragState.hitKey) {
        const id = dragState.hitKey;
        if (dragState.additive) {
          if (state.selectedKeys.has(id)) state.selectedKeys.delete(id);
          else state.selectedKeys.add(id);
        } else {
          state.selectedKeys = new Set([id]);
        }
        updateSelectionUI();
      } else if (!dragState.moved && !dragState.hitKey && !dragState.additive) {
        state.selectedKeys.clear();
        updateSelectionUI();
      }
    }
    dragState = null;
  });

  /* Lighting: effect gallery */
  $("fx-grid").addEventListener("click", (ev) => {
    const card = ev.target.closest(".fx-card");
    if (card) selectEffect(card.dataset.effect);
  });

  /* Lighting: colors */
  const bindColor = (inputId, hexId, key) => {
    const color = $(inputId);
    const hex = $(hexId);
    color.addEventListener("input", () => {
      state[key] = color.value;
      hex.value = color.value;
      paintKeyboard();
      scheduleApply();
    });
    hex.addEventListener("input", () => {
      if (/^#[0-9a-fA-F]{6}$/.test(hex.value)) {
        state[key] = hex.value.toLowerCase();
        color.value = state[key];
        paintKeyboard();
        scheduleApply();
      }
    });
    hex.addEventListener("blur", () => {
      hex.value = state[key];
    });
  };
  bindColor("color1", "color1-hex", "color1");
  bindColor("color2", "color2-hex", "color2");

  /* Lighting: speed */
  $("speed").addEventListener("input", () => {
    const slider = $("speed");
    state.speed = Number(slider.value);
    $("speed-value").textContent = state.speed.toFixed(2);
    updateRangeFill(slider);
    paintKeyboard();
    scheduleApply();
  });

  $("reset-tune").addEventListener("click", () => {
    const fx = EFFECT_MAP[state.effectId] || EFFECT_MAP.off;
    state.color1 = "#4f8cff";
    state.color2 = "#ff4d8d";
    if (fx.speed != null) state.speed = fx.speed;
    renderTune();
    updatePreviewOnly();
    applyEffect(currentSpec());
  });

  /* Lighting: brightness (0-100% slider) */
  $("brightness-slider").addEventListener("input", (ev) => {
    scheduleBrightnessPercent(Number(ev.target.value));
  });

  /* Keys & Wheel Profiles */
  $("wheel-profiles-list").addEventListener("click", (ev) => {
    const row = ev.target.closest(".wheel-row");
    if (!row) return;
    const idx = Number(row.dataset.idx);
    const p = state.wheelProfiles[idx];
    if (!p) return;
    if (ev.target.closest('[data-role="wheel-edit"]')) {
      openWheelEditor(idx);
    } else if (ev.target.closest('[data-role="wheel-activate"]')) {
      setWheelMode(p.id);
    }
  });
  $("wheel-profiles-list").addEventListener("change", (ev) => {
    if (ev.target.dataset.role !== "wheel-enable") return;
    const idx = Number(ev.target.closest(".wheel-row")?.dataset.idx);
    if (!Number.isInteger(idx) || !state.wheelProfiles[idx]) return;
    state.wheelProfiles[idx].enabled = ev.target.checked;
    persistWheelProfiles("Updated wheel cycle");
  });
  $("wheel-add-btn").addEventListener("click", () => {
    const id = `custom_${Date.now().toString(36)}`;
    state.wheelProfiles.push({
      id,
      name: "Custom",
      color: [79, 140, 255],
      enabled: true,
      cw: { type: "key", code: 27 },
      ccw: { type: "key", code: 26 },
    });
    renderWheelProfiles();
    openWheelEditor(state.wheelProfiles.length - 1);
  });
  $("wheel-reset-btn").addEventListener("click", () => {
    state.wheelProfiles = [
      { id: "volume", name: "Volume", color: [0, 210, 255], enabled: true, cw: { type: "system", action: "volume_up" }, ccw: { type: "system", action: "volume_down" } },
      { id: "brightness", name: "Brightness", color: [255, 235, 180], enabled: true, cw: { type: "brightness_step", delta: 10 }, ccw: { type: "brightness_step", delta: -10 } },
      { id: "scroll", name: "Scroll", color: [50, 230, 130], enabled: true, cw: { type: "mouse_scroll", delta: 1 }, ccw: { type: "mouse_scroll", delta: -1 } },
      { id: "track", name: "Track", color: [170, 90, 255], enabled: true, cw: { type: "system", action: "next_track" }, ccw: { type: "system", action: "prev_track" } },
      { id: "zoom", name: "Zoom", color: [255, 140, 40], enabled: true, cw: { type: "combo", codes: [29, 13] }, ccw: { type: "combo", codes: [29, 12] } },
      { id: "app_switch", name: "App Switch", color: [255, 77, 141], enabled: true, cw: { type: "combo", codes: [56, 15] }, ccw: { type: "combo", codes: [56, 42, 15] } },
    ];
    state.wheelMode = "volume";
    $("wheel-editor").classList.add("hidden");
    persistWheelProfiles("Reset wheel profiles to defaults");
  });
  $("wheel-save-btn").addEventListener("click", () => {
    const p = state.wheelProfiles[state.editingWheelIdx];
    if (!p) return;
    p.name = $("wheel-edit-name").value.trim() || p.name;
    p.color = hexToRgb($("wheel-edit-color").value);
    const cw = WHEEL_ACTION_PRESETS.find((pr) => pr.key === $("wheel-edit-cw").value);
    const ccw = WHEEL_ACTION_PRESETS.find((pr) => pr.key === $("wheel-edit-ccw").value);
    if (cw) p.cw = cw.action;
    if (ccw) p.ccw = ccw.action;
    $("wheel-editor").classList.add("hidden");
    persistWheelProfiles(`Saved “${p.name}”`);
  });
  $("wheel-delete-btn").addEventListener("click", () => {
    if (state.wheelProfiles.length <= 1) return;
    state.wheelProfiles.splice(state.editingWheelIdx, 1);
    if (!state.wheelProfiles.some((p) => p.id === state.wheelMode)) {
      state.wheelMode = state.wheelProfiles[0].id;
    }
    $("wheel-editor").classList.add("hidden");
    persistWheelProfiles("Deleted wheel profile");
  });
  $("wheel-close-btn").addEventListener("click", () => $("wheel-editor").classList.add("hidden"));

  $("keys-keyboard").addEventListener("click", (ev) => {
    const keyEl = ev.target.closest("[data-bind-key]");
    if (keyEl && !keyEl.classList.contains("non-bindable")) {
      loadBindEditor(keyEl.dataset.bindKey);
    }
  });
  $("bind-key-pills").addEventListener("click", (ev) => {
    const btn = ev.target.closest("[data-bind-key]");
    if (btn) loadBindEditor(btn.dataset.bindKey);
  });
  $("bind-action-type").addEventListener("change", updateBindFormVisibility);
  $("bind-save-btn").addEventListener("click", saveCurrentBinding);
  $("bind-reset-btn").addEventListener("click", async () => {
    $("bind-action-type").value = "default";
    await saveCurrentBinding();
  });
  $("bind-capture-btn").addEventListener("click", () => {
    state.capturingKey = !state.capturingKey;
    state.recordingMacro = false;
    $("bind-capture-btn").textContent = state.capturingKey ? "Listening… (Esc to stop)" : "Press keys…";
    if (state.capturingKey) state.capturedCodes = [];
  });
  $("macro-record-btn").addEventListener("click", () => {
    state.recordingMacro = !state.recordingMacro;
    state.capturingKey = false;
    state.macroLastTime = performance.now();
    $("macro-record-btn").textContent = state.recordingMacro ? "Stop recording" : "Record macro";
  });
  $("macro-clear-btn").addEventListener("click", () => {
    state.macroSteps = [];
    $("macro-summary").textContent = "0 steps";
  });
  $("bindings-list").addEventListener("click", async (ev) => {
    const row = ev.target.closest(".device-row");
    const keyId = row?.dataset.key;
    if (!keyId) return;
    if (ev.target.closest('[data-role="clear-binding"]')) {
      try {
        await invoke("clear_binding", { keyId });
        delete state.bindings[keyId];
        renderBindings();
        toast(`Removed binding for ${keyId.toUpperCase()}`, "ok");
      } catch (err) {
        toast(String(err), "err");
      }
    } else {
      loadBindEditor(keyId);
    }
  });

  /* Layers */
  $("add-layer").addEventListener("click", addLayer);
  $("clear-layers").addEventListener("click", () => {
    state.layers = [];
    renderLayers();
  });
  $("layers-list").addEventListener("click", (ev) => {
    const btn = ev.target.closest('[data-role="remove"]');
    if (!btn) return;
    const row = btn.closest(".layer-row");
    const index = Number(row?.dataset.index);
    if (Number.isInteger(index)) {
      state.layers.splice(index, 1);
      renderLayers();
    }
  });
  $("layers-list").addEventListener("input", (ev) => {
    const row = ev.target.closest(".layer-row");
    if (!row) return;
    const index = Number(row.dataset.index);
    const layer = state.layers[index];
    if (!layer) return;
    const role = ev.target.dataset.role;
    if (role === "c1") layer.color1 = ev.target.value;
    if (role === "c2") layer.color2 = ev.target.value;
    if (role === "opacity") {
      layer.opacity = Number(ev.target.value);
      const out = row.querySelector(".layer-opacity output");
      if (out) out.textContent = `${Math.round(layer.opacity)}%`;
      updateRangeFill(ev.target);
    }
  });
  $("layers-list").addEventListener("change", (ev) => {
    const row = ev.target.closest(".layer-row");
    const index = Number(row?.dataset.index);
    if (!Number.isInteger(index) || !state.layers[index]) return;
    if (ev.target.dataset.role === "kind") {
      state.layers[index].kind = ev.target.value;
      renderLayers();
    } else if (ev.target.dataset.role === "blend") {
      state.layers[index].blend = ev.target.value;
    } else if (ev.target.dataset.role === "mask") {
      if (ev.target.value === "__selected__") {
        if (!state.selectedKeys.size) {
          toast("Select keys on the keyboard first", "err");
          renderLayers();
          return;
        }
        state.layers[index].mask = [...state.selectedKeys].sort().join("+");
      } else {
        state.layers[index].mask = ev.target.value;
      }
      renderLayers();
    }
  });
  $("apply-layers").addEventListener("click", () => {
    if (!state.layers.length) return;
    const spec = state.layers.map(layerSpec).join(",");
    clearTimeout(applyTimer);
    applyEffect(spec, { syncTune: false, toast: "Custom mix applied" });
  });

  /* Profiles */
  $("save-profile").addEventListener("click", saveProfile);
  $("import-ckb-btn").addEventListener("click", () => $("import-ckb-file").click());
  $("import-ckb-file").addEventListener("change", async (ev) => {
    const file = ev.target.files?.[0];
    ev.target.value = "";
    if (!file) return;
    const defaultName = file.name.replace(/\.(ckb-rust\.json|json|ckb|txt|ini)$/i, "").slice(0, 48) || "Imported";
    const fallbackName = $("profile-name").value.trim() || defaultName;
    try {
      const contents = await file.text();
      const trimmed = contents.trim();
      if (file.name.toLowerCase().endsWith(".json") || trimmed.startsWith("{")) {
        const data = JSON.parse(trimmed);
        const name = ($("profile-name").value.trim() || data.name || defaultName).slice(0, 48);
        const spec = String(data.effect || "off");
        const brightness = Math.max(0, Math.min(3, Number(data.brightness ?? 3)));
        await invoke("save_profile", { name, spec, brightness });
        if (typeof data.app_match === "string" && data.app_match.trim()) {
          await invoke("set_profile_app_match", { name, pattern: data.app_match.trim() });
        }
        $("profile-name").value = "";
        await refreshProfiles();
        toast(`Imported “${name}”`, "ok");
      } else {
        await invoke("import_ckb_profile", { name: fallbackName, contents });
        $("profile-name").value = "";
        await refreshProfiles();
        toast(`Imported “${fallbackName}”`, "ok");
      }
    } catch (err) {
      toast(String(err), "err");
    }
  });
  $("profile-name").addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") saveProfile();
  });
  $("profiles-list").addEventListener("click", (ev) => {
    const btn = ev.target.closest("[data-action]");
    if (!btn) return;
    const card = btn.closest(".profile-card");
    const index = Number(card?.dataset.index);
    const profile = Number.isInteger(index) ? state.profiles[index] : null;
    if (!profile) return;
    if (btn.dataset.action === "apply") applyProfile(profile);
    if (btn.dataset.action === "export") exportProfile(profile);
    if (btn.dataset.action === "delete") deleteProfile(profile);
  });
  $("profiles-list").addEventListener("keydown", (ev) => {
    if (ev.key === "Enter" && ev.target.matches('[data-role="app-match"]')) {
      ev.target.blur();
    }
  });
  $("profiles-list").addEventListener("change", async (ev) => {
    const input = ev.target.closest('[data-role="app-match"]');
    if (!input) return;
    const card = input.closest(".profile-card");
    const index = Number(card?.dataset.index);
    const profile = Number.isInteger(index) ? state.profiles[index] : null;
    if (!profile) return;
    const pattern = input.value.trim();
    try {
      await invoke("set_profile_app_match", { name: profile.name, pattern });
      profile.appMatch = pattern;
      toast(pattern ? `Auto-switch set for “${profile.name}”` : `Cleared auto-switch for “${profile.name}”`, "ok");
    } catch (err) {
      input.value = profile.appMatch || "";
      toast(String(err), "err");
    }
  });

  /* Device */
  $("poll-rates").addEventListener("click", (ev) => {
    const btn = ev.target.closest(".seg-btn");
    if (btn) setPollRate(Number(btn.dataset.hz));
  });
  const winlockCb = $("winlock-checkbox");
  if (winlockCb) {
    winlockCb.addEventListener("change", async () => {
      const locked = winlockCb.checked;
      try {
        await invoke("set_win_lock", { locked });
        setWinLockUI(locked);
        toast(locked ? "Win-Lock enabled" : "Win-Lock disabled", "ok");
      } catch (err) {
        setWinLockUI(!locked);
        toast(String(err), "err");
      }
    });
  }

  /* Mouse Performance (DPI stages + Angle Snapping) */
  let dpiStage = 0;
  let dpiTimer = null;
  const pushDpi = () => {
    const x = Number($("dpi-x-slider")?.value || 800);
    const y = Number($("dpi-y-slider")?.value || x);
    if ($("dpi-x-value")) $("dpi-x-value").textContent = String(x);
    if ($("dpi-y-value")) $("dpi-y-value").textContent = String(y);
    if ($("dpi-current")) $("dpi-current").textContent = x === y ? `${x} DPI` : `${x}×${y} DPI`;
    clearTimeout(dpiTimer);
    dpiTimer = setTimeout(() => {
      invoke("set_dpi", { stage: dpiStage, x, y }).catch((err) => toast(String(err), "err"));
    }, 120);
  };
  const dpiStagesEl = $("dpi-stages");
  if (dpiStagesEl) {
    dpiStagesEl.addEventListener("click", (ev) => {
      const btn = ev.target.closest("[data-stage]");
      if (!btn) return;
      dpiStage = Number(btn.dataset.stage) || 0;
      dpiStagesEl.querySelectorAll(".seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
      pushDpi();
    });
  }
  const dpiX = $("dpi-x-slider");
  if (dpiX) {
    dpiX.addEventListener("input", () => {
      updateRangeFill(dpiX);
      pushDpi();
    });
  }
  const dpiY = $("dpi-y-slider");
  if (dpiY) {
    dpiY.addEventListener("input", () => {
      updateRangeFill(dpiY);
      pushDpi();
    });
  }
  const snapCb = $("anglesnap-checkbox");
  if (snapCb) {
    snapCb.addEventListener("change", async () => {
      const enabled = snapCb.checked;
      try {
        await invoke("set_angle_snap", { enabled });
        if ($("anglesnap-label")) $("anglesnap-label").textContent = enabled ? "On" : "Off";
        toast(enabled ? "Angle snapping enabled" : "Angle snapping disabled", "ok");
      } catch (err) {
        snapCb.checked = !enabled;
        toast(String(err), "err");
      }
    });
  }

  /* Quick topbar Hardware Mode button */
  const hwBtn = $("hw-mode-btn");
  if (hwBtn) {
    hwBtn.addEventListener("click", () => selectEffect("off"));
  }

  /* Multi-device Sync All toggle */
  const syncAllCb = $("sync-all-checkbox");
  if (syncAllCb) {
    syncAllCb.addEventListener("change", async () => {
      const enabled = syncAllCb.checked;
      try {
        await invoke("set_sync_all", { enabled });
        toast(enabled ? "Syncing lighting across all devices" : "Sync All disabled", "ok");
      } catch (err) {
        syncAllCb.checked = !enabled;
        toast(String(err), "err");
      }
    });
  }

  /* Effect category filter bar */
  const catBar = $("fx-category-bar");
  if (catBar) {
    catBar.addEventListener("click", (ev) => {
      const btn = ev.target.closest(".seg-btn");
      if (!btn) return;
      state.effectCategory = btn.dataset.cat || "all";
      catBar.querySelectorAll(".seg-btn").forEach((b) => {
        b.classList.toggle("active", b === btn);
      });
      renderGallery();
    });
  }

  /* Brightness quick presets */
  const bp = $("bright-presets");
  if (bp) {
    bp.addEventListener("click", (ev) => {
      const btn = ev.target.closest("[data-pct]");
      if (!btn) return;
      const pct = Number(btn.dataset.pct);
      state.brightnessPct = pct;
      const sl = $("brightness-slider");
      if (sl) {
        sl.value = pct;
        updateRangeFill(sl);
      }
      updateBrightnessUI();
      clearTimeout(brightTimer);
      invoke("set_brightness_percent", { pct }).catch((err) => toast(String(err), "err"));
    });
  }

  /* Swap Primary & Secondary colors */
  const swapBtn = $("swap-colors-btn");
  if (swapBtn) {
    swapBtn.addEventListener("click", () => {
      [state.color1, state.color2] = [state.color2, state.color1];
      renderTune();
      paintKeyboard();
      scheduleApply();
    });
  }

  /* Tune quick swatches */
  const tuneSw = $("tune-swatches");
  if (tuneSw) {
    tuneSw.addEventListener("click", (ev) => {
      const btn = ev.target.closest("[data-color]");
      if (!btn) return;
      state.color1 = btn.dataset.color.toLowerCase();
      $("color1").value = state.color1;
      $("color1-hex").value = state.color1;
      paintKeyboard();
      scheduleApply();
    });
  }

  /* Wootility-style Quick Action tiles (Keys tab) */
  const qaGrid = $("quick-actions-grid");
  if (qaGrid) {
    qaGrid.addEventListener("click", (ev) => {
      const tile = ev.target.closest("[data-sys]");
      if (!tile) return;
      const sys = tile.dataset.sys;
      $("bind-action-type").value = "system";
      $("bind-action-type").dispatchEvent(new Event("change"));
      $("bind-system-select").value = sys;
      qaGrid.querySelectorAll(".qa-tile").forEach((t) => t.classList.toggle("active", t === tile));
      saveCurrentBinding();
    });
  }

  /* Delegated live hover readouts under Lighting & Keys keyboards */
  const lKb = $("keyboard");
  const lBar = $("lighting-hover-bar");
  if (lKb && lBar) {
    lKb.addEventListener("mouseover", (ev) => {
      const key = ev.target.closest(".key");
      if (!key) return;
      const id = key.dataset.keyId || "";
      const zone = key.dataset.zone || "";
      const hex = state.perKeyColors.get(id) || "";
      lBar.firstElementChild.innerHTML = `<strong>${escapeHtml(id.toUpperCase())}</strong> &nbsp;·&nbsp; ${escapeHtml(zone)}${hex ? ` &nbsp;·&nbsp; ${escapeHtml(hex)}` : ""}`;
    });
    lKb.addEventListener("mouseleave", () => {
      lBar.firstElementChild.textContent = "Hover a key to inspect · Drag to box-select";
    });
  }
  const kKb = $("keys-keyboard");
  const kBar = $("keys-hover-bar");
  if (kKb && kBar) {
    kKb.addEventListener("mouseover", (ev) => {
      const key = ev.target.closest(".key");
      if (!key || key.classList.contains("non-bindable")) return;
      const id = key.dataset.keyId || "";
      const bound = state.bindings[id];
      const summary = bound ? bound.type.replace("_", " ") : "default";
      kBar.firstElementChild.innerHTML = `<strong>${escapeHtml(id.toUpperCase())}</strong> &nbsp;·&nbsp; ${escapeHtml(summary)}`;
    });
    kKb.addEventListener("mouseleave", () => {
      kBar.firstElementChild.textContent = "Hover or click any key · Green dot marks custom bindings";
    });
  }
  $("device-list").addEventListener("click", async (ev) => {
    const row = ev.target.closest("[data-device-id]");
    const id = row?.dataset?.deviceId;
    if (!id || id === state.activeDeviceId) return;
    try {
      await invoke("set_active_device", { id });
      state.activeDeviceId = id;
      renderDevices();
      await loadKeymap();
      await refreshCurrentOnly();
      await refreshDetails();
      toast(`Switched to ${id}`, "ok");
    } catch (err) {
      toast(String(err), "err");
    }
  });

  /* Capture shortcuts, record macros, or flash reactive preview */
  window.addEventListener("keydown", (ev) => {
    if (state.capturingKey) {
      ev.preventDefault();
      if (ev.code === "Escape") {
        state.capturingKey = false;
        $("bind-capture-btn").textContent = "Press keys…";
        return;
      }
      const code = KEY_CODE_MAP[ev.code];
      if (code && !state.capturedCodes.includes(code)) {
        state.capturedCodes.push(code);
        $("bind-capture-preview").textContent = state.capturedCodes.map((c) => `#${c}`).join(" + ");
      }
      return;
    }
    if (state.recordingMacro && !ev.repeat) {
      ev.preventDefault();
      const code = KEY_CODE_MAP[ev.code];
      if (code) {
        const now = performance.now();
        const dt = Math.round(now - state.macroLastTime);
        if (state.macroSteps.length > 0 && dt >= 10) {
          state.macroSteps.push({ type: "delay", ms: Math.min(dt, 5000) });
        }
        state.macroSteps.push({ type: "key_down", code });
        state.macroLastTime = now;
        $("macro-summary").textContent = `${state.macroSteps.length} steps`;
      }
      return;
    }
    if (state.composite) return;
    const fx = EFFECT_MAP[state.effectId];
    if (!fx || fx.kind !== "reactive") return;
    const wrap = $("keyboard-wrap");
    wrap.classList.remove("tap");
    void wrap.offsetWidth;
    wrap.classList.add("tap");
    setTimeout(() => wrap.classList.remove("tap"), 460);
  });
  window.addEventListener("keyup", (ev) => {
    if (!state.recordingMacro) return;
    const code = KEY_CODE_MAP[ev.code];
    if (!code) return;
    const now = performance.now();
    const dt = Math.round(now - state.macroLastTime);
    if (dt >= 10) {
      state.macroSteps.push({ type: "delay", ms: Math.min(dt, 5000) });
    }
    state.macroSteps.push({ type: "key_up", code });
    state.macroLastTime = now;
    $("macro-summary").textContent = `${state.macroSteps.length} steps`;
  });

  window.addEventListener("focus", refreshCurrentOnly);
  const syncAnimPause = () => {
    const onLighting = $("section-lighting")?.classList.contains("active");
    document.body.classList.toggle("anim-paused", document.visibilityState === "hidden" || !onLighting);
  };
  document.addEventListener("visibilitychange", syncAnimPause);
  document.querySelectorAll(".nav").forEach((n) => n.addEventListener("click", () => setTimeout(syncAnimPause, 0)));
  syncAnimPause();
}

window.addEventListener("DOMContentLoaded", () => {
  buildKeyboard();
  renderGallery();
  renderLayers();
  renderProfiles();
  bindEvents();
  renderLighting();
  refreshAll();
  if (window.__TAURI__?.event?.listen) {
    window.__TAURI__.event.listen("daemon-state", (ev) => {
      const p = ev.payload || {};
      if (typeof p.effect === "string") {
        state.current = p.effect || "off";
        state.composite = !syncFromSpec(state.current);
      }
      if (typeof p.brightnessPct === "number") {
        state.brightnessPct = p.brightnessPct;
      }
      if (typeof p.wheelMode === "string" && p.wheelMode) {
        state.wheelMode = p.wheelMode;
        renderWheelProfiles();
      }
      if (typeof p.winLock === "boolean") {
        setWinLockUI(p.winLock);
      }
      renderLighting();
    });
    window.__TAURI__.event.listen("daemon-devices", () => {
      refreshAll();
    });
  }
});
