/**
 * D7 TypeScript/Node Test SDK client over the single Rust Development Runtime HTTP protocol.
 * Shares request/response, Lease, and OperationResult 0.2 semantics identically with CLI & MCP.
 */
import crypto from "node:crypto";

export class GpuiTestSdkClient {
  constructor({ endpoint = "http://127.0.0.1:8787", token = "local-dev-token", principalId = "ts-sdk" } = {}) {
    this.endpoint = endpoint.replace(/\/+$/, "");
    this.token = token;
    this.principalId = principalId;
    this.leaseEpoch = null;
  }

  async call(method, params = {}) {
    const res = await fetch(`${this.endpoint}/runtime/v1/rpc`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "Authorization": `Bearer ${this.token}`,
      },
      body: JSON.stringify({
        request_id: `ts-${crypto.randomUUID()}`,
        principal_id: this.principalId,
        lease_epoch: this.leaseEpoch,
        method,
        params,
      }),
    });
    if (!res.ok) {
      throw new Error(`HTTP ${res.status} calling ${method}`);
    }
    return res.json();
  }

  async acquireController(ttlSecs = 600) {
    const res = await this.call("session.lease.acquire", { role: "controller", ttlSecs });
    if (!res.ok) throw new Error(`acquireController failed: ${JSON.stringify(res)}`);
    this.leaseEpoch = res.data.lease_epoch;
    return this.leaseEpoch;
  }

  observe() { return this.call("ui.observe", {}); }
  query(criteria) { return this.call("ui.query", criteria); }
  act(targetId, action = "click", value = undefined) {
    return this.call("ui.act", { targetId, action, value });
  }
  hotReload() { return this.call("session.hot_reload", {}); }
  trace(filter = {}) { return this.call("trace.query", filter); }
  runScenario(scenario) { return this.call("scenario.run", { scenario }); }
  grantCapability(capabilityId, scope = { kind: "persistent" }) {
    return this.call("capability.grant", { capabilityId, scope });
  }
}
