"""Check that hosted workflows require an explicit, exact-commit dispatch."""
from pathlib import Path

import yaml


ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"
EXPECTED = {"native-pr.yml", "windows-preview.yml", "windows-installed-uia.yml"}
assert {path.name for path in WORKFLOWS.glob("*.yml")} == EXPECTED

for filename in EXPECTED:
    workflow = yaml.load((WORKFLOWS / filename).read_text(), Loader=yaml.BaseLoader)
    assert set(workflow["on"]) == {"workflow_dispatch"}, filename
    inputs = workflow["on"]["workflow_dispatch"]["inputs"]
    assert inputs["expected_sha"]["required"] == "true", filename
    assert workflow["permissions"]["contents"] == "read", filename

preview = yaml.load((WORKFLOWS / "windows-preview.yml").read_text(), Loader=yaml.BaseLoader)
assert preview["jobs"]["windows-x64"]["if"] == "inputs.reuse_installer_run_id == ''"
publish = preview["jobs"]["publish"]
assert "github.ref == 'refs/heads/main'" in publish["if"]
assert "inputs.publish_release" in publish["if"]
assert "needs.windows-x64.result == 'success'" in publish["if"]
assert publish["permissions"] == {"actions": "read", "contents": "write", "statuses": "write"}

for event in ("draft open", "draft synchronize", "ready", "reopen", "main push", "tag push", "release"):
    # There is no matching automatic event in any hosted workflow.
    assert all(set(yaml.load(path.read_text(), Loader=yaml.BaseLoader)["on"]) == {"workflow_dispatch"}
               for path in WORKFLOWS.glob("*.yml")), event

print("PASS: all hosted workflows are manual; exact SHA and main-only publication guards are present")
