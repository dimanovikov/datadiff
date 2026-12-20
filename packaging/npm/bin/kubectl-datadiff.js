#!/usr/bin/env node
// Thin shim: hand every argument to the native binary and mirror its exit
// code, but start the binary under the kubectl-datadiff name. The binary
// switches to plugin mode by the name it was started under (see
// src/kubectl_plugin.rs), which is what makes `kubectl datadiff` work.
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const binary = path.join(
  __dirname,
  process.platform === "win32" ? "kubectl-datadiff.exe" : "datadiff",
);
const options = { stdio: "inherit" };
if (process.platform !== "win32") {
  // Node passes argv0 through on macOS and Linux; on Windows the binary is
  // copied to kubectl-datadiff.exe by scripts/install.js, so its path
  // already carries the plugin name.
  options.argv0 = "kubectl-datadiff";
}
const result = spawnSync(binary, process.argv.slice(2), options);

if (result.error) {
  console.error(`kubectl-datadiff: ${result.error.message}`);
  process.exit(1);
}
process.exit(result.status ?? 1);
