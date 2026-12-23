const { invoke } = window.__TAURI__.core;

const statusEl = document.getElementById("status");
const currentEl = document.getElementById("current");

function setStatus(text, kind = "") {
  statusEl.textContent = text;
  statusEl.className = "status" + (kind ? " " + kind : "");
}

async function setEffect(spec) {
  try {
    const name = await invoke("set_effect", { spec });
    currentEl.textContent = name;
    setStatus("connected", "ok");
  } catch (err) {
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
    currentEl.textContent = (await invoke("current_effect")) || "off";
  } catch (err) {
    setStatus(String(err), "err");
  }
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

document.querySelectorAll(".chip").forEach((chip) =>
  chip.addEventListener("click", () => {
    document.querySelectorAll(".chip").forEach((c) => c.classList.remove("active"));
    chip.classList.add("active");
    setEffect(chip.dataset.spec);
  })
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

window.addEventListener("DOMContentLoaded", async () => {
  await refreshDevices();
  await refreshCurrent();
});
