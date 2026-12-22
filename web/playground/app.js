// QCC static browser playground (zero bundler, zero external CDN dependencies).
// Expects `./pkg/qcc_wasm.js` built via `wasm-pack` on an online host.

const SAMPLES = {
  bell: `OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
h q[0];
cx q[0], q[1];
`,
  ghz4: `OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
h q[0];
cx q[0], q[1];
cx q[1], q[2];
cx q[2], q[3];
`,
  qft4: `OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
h q[0];
rz(pi/4) q[0];
cx q[1], q[0];
rz(-pi/4) q[0];
cx q[1], q[0];
rz(pi/8) q[0];
cx q[2], q[0];
rz(-pi/8) q[0];
cx q[2], q[0];
rz(pi/16) q[0];
cx q[3], q[0];
rz(-pi/16) q[0];
cx q[3], q[0];
h q[1];
rz(pi/4) q[1];
cx q[2], q[1];
rz(-pi/4) q[1];
cx q[2], q[1];
rz(pi/8) q[1];
cx q[3], q[1];
rz(-pi/8) q[1];
cx q[3], q[1];
h q[2];
rz(pi/4) q[2];
cx q[3], q[2];
rz(-pi/4) q[2];
cx q[3], q[2];
h q[3];
`,
  teleport: `OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
h q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[1] == true) { x q[2]; }
if (c[0] == true) { z q[2]; }
`,
};

const sampleSelect = document.getElementById("sample-select");
const targetSelect = document.getElementById("target-select");
const optSelect = document.getElementById("opt-select");
const qasmInput = document.getElementById("qasm-input");
const compileBtn = document.getElementById("compile-btn");
const outputView = document.getElementById("output-view");
const wasmStatus = document.getElementById("wasm-status");
const tabButtons = Array.from(document.querySelectorAll(".tab"));

let wasmApi = null;
let activeTab = "qasm";
let lastOutputs = {
  qasm: "",
  mlir: "",
  qir: "",
  metrics: "",
};

function renderTab() {
  outputView.textContent = lastOutputs[activeTab] || "";
}

async function initWasm() {
  try {
    const mod = await import("./pkg/qcc_wasm.js");
    if (typeof mod.default === "function") {
      await mod.default();
    }
    wasmApi = mod;
    wasmStatus.textContent = `WASM ready (${mod.qcc_wasm_version()})`;
    wasmStatus.className = "badge badge-ok";
    const presetsJson = JSON.parse(mod.list_target_presets_json());
    if (presetsJson.ok && Array.isArray(presetsJson.presets)) {
      targetSelect.innerHTML = "";
      for (const preset of presetsJson.presets) {
        const opt = document.createElement("option");
        opt.value = preset;
        opt.textContent = preset;
        targetSelect.appendChild(opt);
      }
    }
    runCompile();
  } catch (_err) {
    wasmApi = null;
    wasmStatus.textContent = "Preview mode — build ./pkg/qcc_wasm.js";
    wasmStatus.className = "badge badge-warn";
    const hint = [
      "// `./pkg/qcc_wasm.js` is not built in this static checkout.",
      "// On an online host with wasm32-unknown-unknown + wasm-pack:",
      "//   rustup target add wasm32-unknown-unknown",
      "//   wasm-pack build crates/qcc-wasm --target web --out-dir ../../web/playground/pkg",
      "// Then serve `web/playground/` via any local static HTTP server.",
    ].join("\n");
    lastOutputs = { qasm: hint, mlir: hint, qir: hint, metrics: hint };
    renderTab();
  }
}

function runCompile() {
  if (!wasmApi) {
    renderTab();
    return;
  }
  const src = qasmInput.value;
  const target = targetSelect.value;
  const opt = Number(optSelect.value);

  const comp = JSON.parse(wasmApi.compile_qasm_json(src, target, opt));
  const mlir = JSON.parse(wasmApi.emit_mlir_json(src, "ref"));
  const qir = JSON.parse(wasmApi.emit_qir_json(src, src.includes("if ") ? "adaptive" : "base"));

  lastOutputs = {
    qasm: comp.ok ? comp.qasm : `ERROR: ${comp.error}`,
    mlir: mlir.ok ? mlir.mlir : `ERROR: ${mlir.error}`,
    qir: qir.ok ? qir.qir : `ERROR: ${qir.error}`,
    metrics: JSON.stringify(comp, null, 2),
  };
  renderTab();
}

qasmInput.value = SAMPLES.bell;
sampleSelect.addEventListener("change", () => {
  qasmInput.value = SAMPLES[sampleSelect.value] || SAMPLES.bell;
  runCompile();
});
compileBtn.addEventListener("click", runCompile);
for (const btn of tabButtons) {
  btn.addEventListener("click", () => {
    activeTab = btn.dataset.tab;
    for (const b of tabButtons) b.classList.toggle("active", b === btn);
    renderTab();
  });
}

initWasm();
