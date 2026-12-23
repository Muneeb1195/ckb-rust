const { invoke } = window.__TAURI__.core;

const statusEl = document.getElementById("status");
const currentEl = document.getElementById("current");

function setStatus(text, kind = "") {
  statusEl.textContent = text;
  statusEl.className = "status" + (kind ? " " + kind : "");
}

const chips = document.querySelectorAll(".chip");

function markActive(spec) {
  chips.forEach((c) => c.classList.toggle("active", c.dataset.spec === spec));
}

async function setEffect(spec, chip) {
  const previous = currentEl.textContent;
  if (chip) chips.forEach((c) => c.classList.remove("active"));
  if (chip) chip.classList.add("active");
  try {
    const name = await invoke("set_effect", { spec });
    currentEl.textContent = name;
    markActive(name);
    setStatus("connected", "ok");
  } catch (err) {
    markActive(previous);
    setStatus(String(err), "err");
  }
}

async function refreshDevices() {
  const list = document.getElementById("device-list");
  try {
    const devices = await invoke("devices");
    setStatus("connected", "ok");
    if (!devices.length) {
      list.innerHTML = '<div class="device"><span class="name">No supported devices attached</span></div>';
      return;
    }
    list.innerHTML = devices
      .map(
        (d) => `
        <div class="device">
          <div>
            <div class="name">${escapeHtml(d.name)}</div>
            <div class="id">${escapeHtml(d.id)} · ${escapeHtml(d.protocol)}</div>
          </div>
          <div class="tags">${d.capabilities.map((c) => `<span class="tag">${escapeHtml(c)}</span>`).join("")}</div>
        </div>`
      )
      .join("");
  } catch (err) {
    setStatus(String(err), "err");
  }
}

async function refreshCurrent() {
  try {
    const current = (await invoke("current_effect")) || "off";
    currentEl.textContent = current;
    markActive(current);
  } catch (err) {
    setStatus(String(err), "err");
  }
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

chips.forEach((chip) =>
  chip.addEventListener("click", () => setEffect(chip.dataset.spec, chip))
);

document.getElementById("apply-color").addEventListener("click", () => {
  const hex = document.getElementById("color").value;
  setEffect(`static:${hex}`);
});

document.getElementById("apply-layers").addEventListener("click", () => {
  const spec = document.getElementById("layers").value.trim();
  if (spec) setEffect(spec);
});

document.getElementById("brightness").addEventListener("change", async (ev) => {
  try {
    await invoke("set_brightness", { level: Number(ev.target.value) });
    setStatus("connected", "ok");
  } catch (err) {
    setStatus(String(err), "err");
  }
});

document.querySelectorAll(".nav").forEach((btn) =>
  btn.addEventListener("click", () => {
    document.querySelectorAll(".nav").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    document.querySelectorAll("main > section").forEach((s) => (s.hidden = s.id !== btn.dataset.section));
  })
);

window.addEventListener("focus", refreshCurrent);

window.addEventListener("DOMContentLoaded", async () => {
  await refreshDevices();
  await refreshCurrent();
});
