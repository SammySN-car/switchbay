"""Parse the release workflow and verify the prescribed signing order."""
from pathlib import Path

import yaml


ROOT = Path(__file__).resolve().parents[1]
workflow = yaml.safe_load((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"))
job = workflow["jobs"]["release"]
assert job["runs-on"] == "windows-2025"
assert workflow["on"]["workflow_dispatch"]["inputs"]["dry_run"]["default"] is True
assert workflow["on"]["push"]["tags"] == ["v*"]
steps = job["steps"]
by_id = {step["id"]: step for step in steps if "id" in step}
ordered = [
    "tests", "build_helpers", "sign_helpers", "build_ui", "sign_ui",
    "bundle", "sign_installers", "updater_sig", "update_feed", "checksums",
    "attest", "draft",
]
assert [index for index in by_id if index in ordered] == ordered
assert "--no-binary-patching" in by_id["bundle"]["run"]
assert "cargo build --release --locked -p switchbay-native" in by_id["build_ui"]["run"]
assert by_id["build_helpers"]["env"] == by_id["build_ui"]["env"]
assert "--app-version" in by_id["updater_sig"]["run"]
assert "TAURI_SIGNING_PRIVATE_KEY" in by_id["updater_sig"]["env"]
assert "latest.json" in by_id["update_feed"]["run"]
assert "SHA256SUMS" in by_id["checksums"]["run"]
assert by_id["attest"]["uses"].startswith("actions/attest-build-provenance@")
assert "--draft" in by_id["draft"]["run"]
assert "inputs.dry_run" in by_id["draft"]["if"]
for identifier in ("sign_helpers", "sign_ui", "sign_installers"):
    assert "vars.SIGNPATH_ENABLED == 'true'" in by_id[identifier]["if"]
    assert "conpty.dll" not in by_id[identifier]["with"]["files"]
    assert "OpenConsole.exe" not in by_id[identifier]["with"]["files"]
for step in steps:
    assert "cache" not in step.get("uses", "")
    assert "cache" not in step.get("with", {})

sign = yaml.safe_load((ROOT / ".github/actions/sign-switchbay/action.yml").read_text(encoding="utf-8"))
assert any(step.get("uses", "").startswith("signpath/github-action-submit-signing-request@")
           for step in sign["runs"]["steps"])
print("Release workflow YAML, signing order, conditions and build flags verified.")
