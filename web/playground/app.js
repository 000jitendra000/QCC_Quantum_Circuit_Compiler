const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

const HDR = 'OPENQASM 3.0;\ninclude "stdgates.inc";\n';
const STARTERS = {
  bell: HDR + "qubit[2] q;\nh q[0];\ncx q[0], q[1];\n",
  ghz: HDR + "qubit[4] q;\nh q[0];\ncx q[0], q[1];\ncx q[1], q[2];\ncx q[2], q[3];\n",
  qft: HDR + "qubit[4] q;\nh q[0];\nrz(pi/4) q[0];\ncx q[1], q[0];\nrz(-pi/4) q[0];\ncx q[1], q[0];\nrz(pi/8) q[0];\ncx q[2], q[0];\nrz(-pi/8) q[0];\ncx q[2], q[0];\nrz(pi/16) q[0];\ncx q[3], q[0];\nrz(-pi/16) q[0];\ncx q[3], q[0];\nh q[1];\nrz(pi/4) q[1];\ncx q[2], q[1];\nrz(-pi/4) q[1];\ncx q[2], q[1];\nrz(pi/8) q[1];\ncx q[3], q[1];\nrz(-pi/8) q[1];\ncx q[3], q[1];\nh q[2];\nrz(pi/4) q[2];\ncx q[3], q[2];\nrz(-pi/4) q[2];\ncx q[3], q[2];\nh q[3];\n",
  loop: HDR + "qubit[5] q;\nh q[0];\nfor int i in [0:3] {\n  cx q[i], q[i + 1];\n}\n",
  tele: HDR + "qubit[3] q;\nbit[2] c;\nh q[0];\nh q[1];\ncx q[1], q[2];\ncx q[0], q[1];\nh q[0];\nc[0] = measure q[0];\nc[1] = measure q[1];\nif (c[1] == true) { x q[2]; }\nif (c[0] == true) { z q[2]; }\n",
};

const GROUPS = [
  ["IBM Eagle / Falcon (CX)", ["heavy_hex_27", "heavy_hex_65", "heavy_hex_127"]],
  ["IBM Sherbrooke / Brisbane (ECR)", ["heavy_hex_27_ecr", "heavy_hex_127_ecr"]],
  ["IBM Heron (CZ / fractional RZZ)", ["heron_line_5_fractional", "heavy_hex_133", "heavy_hex_133_fractional", "heavy_hex_156", "heavy_hex_156_fractional"]],
  ["Google grid (CZ / iSWAP)", ["google_grid_cz:3x3", "google_grid_iswap:3x3"]],
  ["Trapped ion, all-to-all (RXX / RZZ)", ["ion_rxx:5", "ion_rzz:5"]],
  ["Neutral atom, king's graph (CZ)", ["neutral_atom_kings:3x3"]],
  ["Generic topologies (CX)", ["linear:5", "ring:5", "grid:2x2", "grid:3x3"]],
];
const PAIRS = [["CX", "cx_count"], ["CZ", "cz_count"], ["RZZ", "rzz_count"], ["iSWAP", "iswap_count"], ["RXX", "rxx_count"], ["ECR", "ecr_count"]];
const EXT = { qasm: "qasm", mlir: "mlir", qir: "ll" };
const PREVIEW_MSG = "WASM bundle not built, so this is preview mode. Build the wasm-pack web bundle so ./pkg/qcc_wasm.js exists, then reload.";

const state = { api: null, tab: "qasm", dialect: "ref", profile: "base", manual: false, dyn: false, text: { qasm: "", mlir: "", qir: "" } };
const el = {
  src: $("#source"), gutter: $("#gutter"), target: $("#target"), targetSlot: $("#target-slot"), custom: $("#custom-target"), customToggle: $("#custom-toggle"),
  run: $("#run-btn"), note: $("#run-note"), badge: $("#engine-badge"), ver: $("#version-pill"), layout: $("#layout-view"), layoutSum: $("#layout-summary"),
};

/* syntax highlighting: [regex, class for each capture group] */
const HL = {
  qasm: [/(\/\/.*)|("[^"\n]*")|\b(OPENQASM|include|qubit|bit|int|uint|float|angle|bool|const|gate|def|for|while|if|else|switch|case|default|in|measure|reset|barrier|let|return|true|false)\b|\b(h|x|y|z|s|sdg|t|tdg|sx|sxdg|rx|ry|rz|p|u|u1|u2|u3|cx|cz|cp|crz|cs|csdg|csx|swap|iswap|rxx|rzz|ecr|ccx|ccz|gphase|id)\b(?=[\s(])|\b(\d[\d_.]*(?:e[+-]?\d+)?|pi)\b/g, ["c", "s", "k", "g", "n"]],
  mlir: [/(\/\/.*)|("[^"\n]*")|(%[\w.$#-]+)|(@[\w.$]+)|(![\w.<>$]+)|\b([a-z_]+\.[a-z_.]+)\b|\b(\d[\d.]*)\b/g, ["c", "s", "v", "g", "t", "k", "n"]],
  qir: [/(;.*)|("[^"\n]*")|(%[\w.$-]+)|(@[\w.$-]+)|\b(define|declare|call|ret|br|label|load|store|alloca|getelementptr|attributes|target|source_filename|unnamed_addr|tail|to|inttoptr|null|true|false|icmp|eq|ne|phi|switch|unreachable)\b|\b(i1|i8|i32|i64|ptr|void|double)\b|\b(\d[\d.]*)\b/g, ["c", "s", "v", "g", "k", "t", "n"]],
};
function hl(text, lang) {
  const [re, cls] = HL[lang];
  re.lastIndex = 0;
  let out = "", last = 0, m;
  while ((m = re.exec(text))) {
    const i = m.slice(1).findIndex((x) => x !== undefined);
    out += esc(text.slice(last, m.index)) + `<span class="${cls[i]}">${esc(m[0])}</span>`;
    last = m.index + m[0].length;
  }
  return out + esc(text.slice(last));
}

/* engine calls: every *_json export returns a string, never throws */
function call(fn) {
  try { return JSON.parse(fn()); } catch (e) { return { ok: false, error: String(e) }; }
}
function setBanner(tab, msg, act, info) {
  const b = $("#b-" + tab);
  $(".msg", b).textContent = msg;
  $(".act", b).hidden = !act;
  b.classList.toggle("info", !!info);
  b.hidden = false;
}
const clearBanner = (tab) => { $("#b-" + tab).hidden = true; };
const opt = () => Number($('input[name="opt"]:checked').value);
const target = () => (el.customToggle.checked && el.custom.value.trim()) || el.target.value;
const isDynamic = (s) => /\b(if|while|switch|reset)\b/.test(s.replace(/\/\/.*$/gm, ""));

function setOutput(tab, text) {
  state.text[tab] = text;
  const code = $("#out-" + tab);
  code.className = text ? "" : "empty";
  if (text) code.innerHTML = hl(text, tab);
  else code.textContent = { qasm: "Compile a circuit to see the target-ready OpenQASM 3 here.", mlir: "Compile a circuit to emit MLIR.", qir: "Compile a circuit to emit QIR 2.0 (LLVM IR)." }[tab];
}

function setMetrics(r, ms) {
  const v = (id, t) => { $("#" + id).textContent = t; };
  if (!r) { ["m-time", "m-gates", "m-2q", "m-depth", "m-swaps", "m-qubits"].forEach((id) => v(id, "\u2013")); $("#m-legal").textContent = "\u2013"; $("#m-2q-pills").innerHTML = ""; return; }
  v("m-time", ms.toFixed(1) + " ms");
  $("#m-legal").innerHTML = r.legal ? '<span class="badge ok">Legal</span>' : '<span class="badge bad">Illegal</span>';
  v("m-gates", r.gate_count); v("m-2q", r.two_q_count); v("m-depth", r.depth); v("m-swaps", r.swaps);
  v("m-qubits", r.num_logical_qubits + " / " + r.num_physical_qubits);
  $("#m-2q-pills").innerHTML = PAIRS.filter(([, k]) => r[k] > 0).map(([n, k]) => `<i>${n} ${r[k]}</i>`).join("");
}

function renderLayout(r) {
  const a = r.initial_layout, b = r.final_layout, P = r.num_physical_qubits;
  const at = (l) => new Map(l.map((p, q) => [p, q]));
  const ia = at(a), fb = at(b);
  const moved = a.filter((p, q) => p !== b[q]).length;
  const used = new Set([...a, ...b]).size;
  const rows = a.map((p, q) => `<li class="${p === b[q] ? "stay" : "move"}"><b>q[${q}]</b><span>P${p}</span><span>&rarr;</span><span>P${b[q]}</span><em>${p === b[q] ? "stayed" : "routed"}</em></li>`).join("");
  let cells = "";
  for (let p = 0; p < P; p++) {
    const s = ia.get(p), e = fb.get(p);
    const cls = s === undefined && e === undefined ? "idle" : s === e ? "stay" : "move";
    const body = cls === "idle" ? "idle" : s === e ? `q[${s}]` : `${s === undefined ? "\u2013" : "q[" + s + "]"}&rarr;${e === undefined ? "\u2013" : "q[" + e + "]"}`;
    cells += `<div class="cell ${cls}" title="Physical qubit ${p}"><b>P${p}</b>${body}</div>`;
  }
  const summary = `${moved} of ${a.length} logical qubits ended on a different physical qubit after routing. ${used} of ${P} physical qubits are occupied at start or end; ${P - used} stay idle in |0\u27E9.`;
  el.layoutSum.textContent = summary;
  el.layoutSum.title = summary;
  el.layout.innerHTML = `<div class="lay-cols"><div><h3>Logical to physical (start, then end)</h3><ul class="map">${rows}</ul></div><div><h3>Physical qubit occupancy (start &rarr; end)</h3><div class="grid">${cells}</div></div></div>`;
}

function setRunNote(text) {
  el.note.textContent = text;
  el.note.title = text;
}

function renderCompile(r, ms) {
  if (!r.ok) {
    setMetrics(null); setOutput("qasm", "");
    el.layoutSum.textContent = "No layout: the compile failed.";
    el.layoutSum.title = el.layoutSum.textContent;
    el.layout.innerHTML = '<p class="empty">No layout: the compile failed.</p>';
    setBanner("qasm", r.error); setBanner("layout", r.error);
    setRunNote("Compile failed.");
    return;
  }
  clearBanner("qasm"); clearBanner("layout");
  setMetrics(r, ms); setOutput("qasm", r.qasm); renderLayout(r);
  setRunNote(`Compiled for ${r.target} at O${r.opt_level} in ${ms.toFixed(1)} ms.`);
}

function emit(kind) {
  const src = el.src.value;
  if (!state.api) return setBanner(kind, PREVIEW_MSG, false, true);
  if (!src.trim()) return setBanner(kind, "Add OpenQASM 3 source first.");
  const r = call(() => (kind === "mlir" ? state.api.emit_mlir_json(src, state.dialect) : state.api.emit_qir_json(src, state.profile)));
  if (r.ok) { clearBanner(kind); setOutput(kind, r[kind]); }
  else {
    setOutput(kind, "");
    const offerAdaptive = kind === "qir" && state.profile === "base" && /adaptive|base profile|control flow|reset|measure|branch|if|while|switch/i.test(r.error);
    setBanner(kind, r.error, offerAdaptive);
  }
}

async function run() {
  const src = el.src.value;
  if (!state.api) return setBanner(state.tab, PREVIEW_MSG, false, true);
  if (!src.trim()) return setBanner(state.tab, "Add OpenQASM 3 source first.");
  if (el.customToggle.checked && !el.custom.value.trim()) {
    return setBanner(state.tab, "Enter a custom target spec (e.g. grid:4x4, ring:8, ion_rxx:6).");
  }
  setOutput("mlir", ""); setOutput("qir", "");
  clearBanner("mlir"); clearBanner("qir");
  el.run.disabled = true;
  await new Promise((res) => requestAnimationFrame(res));
  const t0 = performance.now();
  const r = call(() => state.api.compile_qasm_json(src, target(), opt()));
  const ms = performance.now() - t0;
  renderCompile(r, ms);
  if (state.tab === "mlir" || state.tab === "qir") emit(state.tab);
  el.run.disabled = false;
}

/* tabs */
function setTab(t, focus) {
  state.tab = t;
  $$(".tabs [role=tab]").forEach((b) => { const on = b.dataset.tab === t; b.setAttribute("aria-selected", on); b.tabIndex = on ? 0 : -1; if (on && focus) b.focus(); });
  $$(".panel").forEach((p) => { p.hidden = p.id !== "p-" + t; });
  if ((t === "mlir" || t === "qir") && state.api && !state.text[t] && el.src.value.trim()) emit(t);
  if (!state.api) setBanner(t, PREVIEW_MSG, false, true);
}

/* editor */
function syncGutter() {
  const n = el.src.value.split("\n").length;
  el.gutter.textContent = Array.from({ length: n }, (_, i) => i + 1).join("\n");
  el.gutter.scrollTop = el.src.scrollTop;
}
function onSource() {
  syncGutter();
  setOutput("mlir", ""); setOutput("qir", "");
  clearBanner("mlir"); clearBanner("qir");
  const dyn = isDynamic(el.src.value);
  if (dyn && !state.dyn && !state.manual && state.profile !== "adaptive") { setProfile("adaptive"); $("#qir-auto").hidden = false; }
  if (!dyn) $("#qir-auto").hidden = true;
  state.dyn = dyn;
  $$(".chip").forEach((c) => c.setAttribute("aria-pressed", STARTERS[c.dataset.starter] === el.src.value));
}
function setProfile(p) {
  state.profile = p;
  $(`input[name="profile"][value="${p}"]`).checked = true;
}
function loadStarter(k) {
  state.manual = false; state.dyn = false;
  el.src.value = STARTERS[k];
  setProfile("base"); $("#qir-auto").hidden = true;
  onSource();
  if (state.api) run();
}

/* clipboard and download */
async function copy(tab, btn) {
  const t = state.text[tab];
  if (!t) return;
  try { await navigator.clipboard.writeText(t); } catch { const ta = document.createElement("textarea"); ta.value = t; document.body.append(ta); ta.select(); document.execCommand("copy"); ta.remove(); }
  const old = btn.textContent; btn.textContent = "Copied"; setTimeout(() => { btn.textContent = old; }, 1200);
}
function download(tab) {
  if (!state.text[tab]) return;
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([state.text[tab]], { type: "text/plain" }));
  a.download = (tab === "qasm" ? "compiled" : tab === "mlir" ? "module." + state.dialect : "module." + state.profile) + "." + EXT[tab];
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

/* targets */
function buildTargets(extra = []) {
  const known = new Set(GROUPS.flatMap(([, v]) => v));
  const groups = GROUPS.map(([l, v]) => [l, v]);
  const more = extra.filter((p) => !known.has(p));
  if (more.length) groups.push(["Other presets from the engine", more]);
  const prev = el.target.value;
  el.target.innerHTML = groups.map(([l, v]) => `<optgroup label="${esc(l)}">${v.map((p) => `<option value="${esc(p)}">${esc(p)}</option>`).join("")}</optgroup>`).join("");
  el.target.value = [...el.target.options].some((o) => o.value === prev) ? prev : "heavy_hex_27";
}

/* theme */
function setTheme(t) {
  document.documentElement.dataset.theme = t;
  $("#theme-btn").setAttribute("aria-label", t === "dark" ? "Switch to light theme" : "Switch to dark theme");
  try { localStorage.setItem("qcc-playground-theme", t); } catch { /* storage unavailable */ }
}

async function loadEngine() {
  try {
    const mod = await import("./pkg/qcc_wasm.js");
    if (typeof mod.default === "function") await mod.default();
    state.api = mod;
    el.ver.textContent = "v" + mod.qcc_wasm_version();
    el.badge.textContent = "Engine ready"; el.badge.dataset.state = "ready";
    const p = call(() => mod.list_target_presets_json());
    if (p.ok) buildTargets(p.presets);
    clearBanner(state.tab);
    run();
  } catch (e) {
    el.badge.textContent = "WASM bundle not built \u2013 preview mode"; el.badge.dataset.state = "preview";
    el.badge.title = String(e);
    setBanner(state.tab, PREVIEW_MSG, false, true);
  }
}

function init() {
  let theme = "dark";
  try { theme = localStorage.getItem("qcc-playground-theme") || "dark"; } catch { /* ignore */ }
  setTheme(theme === "light" ? "light" : "dark");
  $("#theme-btn").addEventListener("click", () => setTheme(document.documentElement.dataset.theme === "dark" ? "light" : "dark"));

  buildTargets();
  loadStarter("bell");
  $$(".chip").forEach((c) => c.addEventListener("click", () => loadStarter(c.dataset.starter)));
  el.src.addEventListener("input", onSource);
  el.src.addEventListener("scroll", () => { el.gutter.scrollTop = el.src.scrollTop; });
  el.src.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { el.src.blur(); return; }
    if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.altKey) { e.preventDefault(); el.src.setRangeText("  ", el.src.selectionStart, el.src.selectionEnd, "end"); onSource(); }
  });
  document.addEventListener("keydown", (e) => { if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); run(); } });
  el.run.addEventListener("click", run);

  el.customToggle.addEventListener("change", () => {
    const on = el.customToggle.checked;
    el.targetSlot.classList.toggle("is-custom", on);
    el.target.disabled = on;
    el.target.tabIndex = on ? -1 : 0;
    el.custom.disabled = !on;
    el.custom.tabIndex = on ? 0 : -1;
    if (on) el.custom.focus();
  });
  $$(".tabs [role=tab]").forEach((b, i, all) => {
    b.addEventListener("click", () => setTab(b.dataset.tab));
    b.addEventListener("keydown", (e) => {
      const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (d) { e.preventDefault(); setTab(all[(i + d + all.length) % all.length].dataset.tab, true); }
    });
  });
  $$('input[name="dialect"]').forEach((r) => r.addEventListener("change", () => { state.dialect = r.value; emit("mlir"); }));
  $$('input[name="profile"]').forEach((r) => r.addEventListener("change", () => { state.profile = r.value; state.manual = true; $("#qir-auto").hidden = true; emit("qir"); }));
  $("#b-qir .act").addEventListener("click", () => { setProfile("adaptive"); state.manual = true; emit("qir"); });
  $$("[data-copy]").forEach((b) => b.addEventListener("click", () => copy(b.dataset.copy, b)));
  $$("[data-dl]").forEach((b) => b.addEventListener("click", () => download(b.dataset.dl)));
  loadEngine();
}
init();
