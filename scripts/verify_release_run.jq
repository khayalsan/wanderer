.repository.full_name == $repo and
.head_sha == $sha and
.head_branch == "main" and
.event == "workflow_dispatch" and
.status == "completed" and
.conclusion == "success" and
.workflow_id == $workflow_id
