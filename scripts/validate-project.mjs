import fs from "node:fs";

const requiredFiles = [
  "AGENTS.md",
  "README.md",
  ".codex/README.md",
  ".codex/workspace-pre-publish-command",
  "docs/product.md",
  "docs/architecture.md",
  "docs/security.md",
  "docs/testing.md",
  "docs/management/INDEX.json",
  "docs/management/PROJECT.json",
  "docs/management/ARCHITECTURE.json",
  "docs/management/PLAN.json",
  "docs/management/VALIDATION.json",
  "docs/management/POLICY.json",
  "docs/management/AUTOMATION.json",
  "docs/management/REVIEW_FINDINGS.json",
  "scripts/bootstrap-frontend-dependencies.sh"
];

const missing = requiredFiles.filter((file) => !fs.existsSync(file));
if (missing.length > 0) {
  throw new Error(`missing managed project files:\n${missing.join("\n")}`);
}

for (const file of requiredFiles.filter((file) => file.endsWith(".json") || file === "AGENTS.md")) {
  JSON.parse(fs.readFileSync(file, "utf8"));
}

const agents = JSON.parse(fs.readFileSync("AGENTS.md", "utf8"));
const index = JSON.parse(fs.readFileSync("docs/management/INDEX.json", "utf8"));
const project = JSON.parse(fs.readFileSync("docs/management/PROJECT.json", "utf8"));
const plan = JSON.parse(fs.readFileSync("docs/management/PLAN.json", "utf8"));
const automation = JSON.parse(fs.readFileSync("docs/management/AUTOMATION.json", "utf8"));
const validation = JSON.parse(fs.readFileSync("docs/management/VALIDATION.json", "utf8"));

const projectId = "collab-markdown-workspace";
const managementFiles = {
  managementIndex: "docs/management/INDEX.json",
  project: "docs/management/PROJECT.json",
  architecture: "docs/management/ARCHITECTURE.json",
  plan: "docs/management/PLAN.json",
  validation: "docs/management/VALIDATION.json",
  policy: "docs/management/POLICY.json",
  automation: "docs/management/AUTOMATION.json",
  reviewFindings: "docs/management/REVIEW_FINDINGS.json"
};

const mappedManagementFiles = (map, context) => {
  for (const [key, path] of Object.entries(managementFiles)) {
    if (map?.[key] !== path) {
      throw new Error(`${context} must map ${key} to ${path}`);
    }
  }
};

if (agents.kind !== "agent_map" || agents.project?.id !== projectId || agents.project?.root !== ".") {
  throw new Error("AGENTS.md must remain the collab-markdown-workspace agent map");
}
mappedManagementFiles(agents.map, "AGENTS.md");
if (index.project?.id !== projectId || index.project?.root !== ".") {
  throw new Error("management index must identify the repository root consistently");
}
mappedManagementFiles(index.layout?.commonFiles, "management index");
if (project.project?.id !== projectId || project.project?.root !== "." || project.project?.repositoryRoot !== ".") {
  throw new Error("project identity must identify this repository root consistently");
}
const activePlan = plan.planningStatus === "active" && plan.nextGoals.length === 1 && plan.nextGoals[0].status === "active";
const completedPlan = plan.planningStatus === "completed" && plan.nextGoals.length === 1 && plan.nextGoals[0].status === "completed";
if ((!activePlan && !completedPlan) || plan.nextGoals[0].priority !== "highest") {
  throw new Error("project must retain exactly one highest-priority active or completed goal");
}
if (plan.implementationRules.maxConcurrentImplementationTasks !== 1 || plan.implementationRules.sameRepositoryParallelWork !== false) {
  throw new Error("project automation must remain single-task serialized");
}
if (automation.execution?.maxConcurrentTasksForTarget !== 1 || automation.execution?.allowSameRepositoryParallelism !== false) {
  throw new Error("automation execution policy must remain serialized");
}
if (automation.progressTracked !== true) {
  throw new Error("automation progress tracking must remain enabled");
}
const requiredCriterionIds = new Set([
  "managed_project_contract_passes",
  "frontend_collaboration_baseline_passes",
  "frontend_dependency_audit_passes",
  "backend_collaboration_baseline_passes",
  "realtime_collaboration_passes",
  "backend_team_authorization_passes",
  "markdown_authoring_security_passes",
  "database_workflow_passes",
  "comments_and_mentions_pass",
  "block_permissions_pass",
  "recoverable_trash_passes",
  "browser_team_workflow_passes"
]);
const actualCriterionIds = new Set(validation.progressCriteria.map((criterion) => criterion.id));
if (
  validation.progressCriteria.length !== requiredCriterionIds.size ||
  [...requiredCriterionIds].some((id) => !actualCriterionIds.has(id)) ||
  validation.progressCriteria.some((criterion) => criterion.blocking !== true)
) {
  throw new Error("all twelve strict progress criteria must remain blocking");
}
if (validation.progressCriteria.reduce((total, criterion) => total + criterion.weight, 0) !== 100) {
  throw new Error("strict progress criteria weights must total 100");
}

const packageValidationCommands = [
  "node scripts/validate-project.mjs",
  "bash scripts/bootstrap-frontend-dependencies.sh && cd Front-End && npm run build && npm run lint && npm run test && npm run typecheck",
  "npm audit --prefix Front-End --audit-level=high",
  "cd Back-End && cargo test",
  "bash scripts/verify-realtime.sh",
  "bash scripts/verify-databases.sh",
  "bash scripts/verify-markdown.sh",
  "bash scripts/verify-discussion.sh",
  "bash scripts/verify-block-permissions.sh",
  "bash scripts/verify-trash.sh",
  "bash scripts/run-e2e.sh"
];
if (JSON.stringify(validation.commands) !== JSON.stringify(packageValidationCommands)) {
  throw new Error("package validation commands must cover every implemented workspace boundary");
}

const frontendBootstrapScript = "scripts/bootstrap-frontend-dependencies.sh";
const frontendBootstrap = fs.readFileSync(frontendBootstrapScript, "utf8");
if (!frontendBootstrap.includes("npm run deps:ci")) {
  throw new Error("frontend dependency bootstrap must retain the lockfile-clean install command");
}
for (const consumer of ["scripts/verify-markdown.sh", "scripts/verify-trash.sh", "scripts/run-e2e.sh"]) {
  const script = fs.readFileSync(consumer, "utf8");
  if (!script.includes(`bash "$repository_root/${frontendBootstrapScript}"`)) {
    throw new Error(`${consumer} must bootstrap frontend dependencies in an isolated checkout`);
  }
}

const publishCommand = fs.readFileSync(".codex/workspace-pre-publish-command", "utf8");
if (publishCommand.includes("scripts/run-e2e.sh")) {
  throw new Error("incremental publish command must not run completion-only browser E2E");
}

console.log("managed project contract ok: one highest-priority serialized goal, twelve blocking progress criteria");
