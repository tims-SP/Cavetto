import type {CavettoTestSdkClient, ScenarioSpec, ScenarioStep} from "@cavetto/test-sdk";
declare const client: CavettoTestSdkClient;
const scenario: ScenarioSpec = {
  scenario_id: "node-sdk-20x-replay",
  scenario_version: "0.1.0",
  description: "Navigate and save after restarting Settings",
  lifecycle_policy: "restart_app",
  steps: [{ action: "navigate", target_id: "main-tabs-data" }],
  assertions: [{ assertion_id: "chart", target_id: "chart-card", kind: "element_exists", expected: true }],
};
const previous = { pid: 41, sessionId: "previous", processInstanceId: "previous-process" };
client.runScenario(scenario, {restartFrom: previous});
const pointer: ScenarioStep = { action: "pointer_down", point: [2,3] };
const timed: ScenarioStep = { action: "clock_advance", value: 16 };
const other: ScenarioStep = { action: "click", target_id: "target", route: "host_input" };
