"""Check that hosted workflows require an explicit, exact-commit dispatch."""
from pathlib import Path
import json
import subprocess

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

guard = ROOT / "scripts" / "verify_release_run.jq"
assert "-f scripts/verify_release_run.jq" in (WORKFLOWS / "windows-preview.yml").read_text()
good = {
    "repository": {"full_name": "khayalsan/wanderer"},
    "head_sha": "a" * 40,
    "head_branch": "main",
    "event": "workflow_dispatch",
    "status": "completed",
    "conclusion": "success",
    "workflow_id": 123,
}

def accepts(run):
    result = subprocess.run(
        ["jq", "-e", "--arg", "sha", "a" * 40, "--arg", "repo", "khayalsan/wanderer",
         "--argjson", "workflow_id", "123", "-f", str(guard)],
        input=json.dumps(run), text=True, capture_output=True, check=False,
    )
    return result.returncode == 0

assert accepts(good)
for field, value in (
    ("repository", {"full_name": "someone/else"}), ("head_sha", "b" * 40),
    ("head_branch", "feature"), ("event", "pull_request"),
    ("status", "in_progress"), ("conclusion", "failure"), ("workflow_id", 999),
):
    assert not accepts({**good, field: value}), field

for event in ("draft open", "draft synchronize", "ready", "reopen", "main push", "tag push", "release"):
    # There is no matching automatic event in any hosted workflow.
    assert all(set(yaml.load(path.read_text(), Loader=yaml.BaseLoader)["on"]) == {"workflow_dispatch"}
               for path in WORKFLOWS.glob("*.yml")), event

print("PASS: all hosted workflows are manual; exact SHA and main-only publication guards are present")
