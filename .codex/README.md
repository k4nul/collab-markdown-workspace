# Workspace Maintainer Compatibility

`workspace-pre-publish-command` is the repository-local publish gate used by
workspace-maintainer. It always validates the managed project contract and adds
frontend, backend, and realtime checks as those implementation surfaces appear.

This incremental publish gate does not define product completion. The five
blocking criteria in `docs/management/VALIDATION.json` remain authoritative,
including the completion-only browser E2E criterion.
