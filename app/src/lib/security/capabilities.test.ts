// V-03 / 12 §6 "No new Tauri capability without review" and 12 §3.5. A change to the
// capability set, the CSP or the plugin list fails here until this pin is updated on purpose.
import { describe, expect, it } from "vitest";
import cap from "../../../src-tauri/capabilities/main.json";
import conf from "../../../src-tauri/tauri.conf.json";
import pkg from "../../../package.json";
import cargo from "../../../src-tauri/Cargo.toml?raw";

const capabilityFiles = Object.keys(import.meta.glob("../../../src-tauri/capabilities/*"));

describe("Tauri security surface", () => {
  it("has one reviewed capability file with exactly the pinned permissions", () => {
    expect(capabilityFiles).toEqual(["../../../src-tauri/capabilities/main.json"]);
    expect(cap.windows).toEqual(["main"]);
    expect("remote" in cap).toBe(false);
    expect([...cap.permissions].sort()).toEqual(
      [
        "core:default",
        "core:window:allow-is-fullscreen",
        "core:window:allow-set-fullscreen",
        "notification:default",
        "dialog:allow-open",
        "global-shortcut:allow-register",
        "global-shortcut:allow-unregister",
        "window-state:default",
        "autostart:allow-enable",
        "autostart:allow-disable",
        "autostart:allow-is-enabled",
      ].sort(),
    );
    const text = JSON.stringify(cap);
    for (const banned of ["shell:", "fs:", "http:", "process:", "opener:"]) {
      expect(text).not.toContain(banned);
    }
  });

  it("keeps the 09 §1 CSP and never disables Tauri's CSP injection", () => {
    expect(conf.app.security.csp).toBe(
      "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; " +
        "img-src 'self' data:; connect-src ipc: http://ipc.localhost",
    );
    expect("dangerousDisableAssetCspModification" in conf.app.security).toBe(false);
    expect("withGlobalTauri" in conf.app).toBe(false);
    expect(conf.plugins.updater.requireSignedVersion).toBe(true);
  });

  it("ships no shell, fs or http plugin", () => {
    const deps = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies });
    expect(deps.filter((d) => /plugin-(shell|fs|http|process|opener)/.test(d))).toEqual([]);
    expect(cargo).not.toMatch(/tauri-plugin-(shell|fs|http|process|opener)/);
  });
});
