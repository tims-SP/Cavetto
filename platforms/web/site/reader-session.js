// Spec: docs/product/features/FTR-ECO-003-article-save.md
// The trusted page owns a single exact registration. Reader prepares each
// snapshot. Only the serial host turn may send a message or commit its reply.
const MAX_SNAPSHOT = 2 << 20;
const exact = (a, b) => JSON.stringify(a) === JSON.stringify(b);

function validSnapshot(snapshot, url) {
  if (snapshot?.version !== 1 || snapshot.url !== url || !Number.isSafeInteger(snapshot.revision) ||
      snapshot.revision < 1 || !Array.isArray(snapshot.articles) || !snapshot.articles.length ||
      snapshot.articles.length > 64 || new TextEncoder().encode(JSON.stringify(snapshot)).length > MAX_SNAPSHOT) return false;
  const ids = new Set();
  for (const row of snapshot.articles) {
    if (typeof row?.id !== "string" || !/^[a-f0-9]{64}$/.test(row.id) || ids.has(row.id) ||
        typeof row.title !== "string" || !row.title || !Array.isArray(row.pages) || !row.pages.length ||
        !row.pages.every(page => typeof page === "string" && page && Array.from(page).length <= 320)) return false;
    ids.add(row.id);
  }
  return true;
}

export function registerSiteFeed(site, host) {
  const {url} = site;
  let catalog, sourceId, snapshot, transfer, result;
  let allowed = false, unavailable = false, declined = false;

  function live() {
    return !!sourceId && !host.signal.aborted && host.catalog() === catalog && site.current();
  }
  function retire() {
    transfer?.controller.abort();
    catalog = sourceId = snapshot = transfer = result = undefined;
    allowed = unavailable = declined = false;
  }
  host.signal.addEventListener("abort", retire, {once:true});
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") transfer?.controller.abort();
  }, {signal:host.signal});

  async function sync() {
    const saved = host.catalog();
    if (live() && saved === catalog) return;
    retire();
    if (host.signal.aborted || !site.current() ||
        saved?.entries.filter(row => row.url === url).length !== 1) return;
    catalog = saved;
    sourceId = crypto.randomUUID();
    try {
      const stored = await host.restore(MAX_SNAPSHOT);
      if (stored !== undefined && !validSnapshot(stored, url)) throw Error("Invalid snapshot");
      if (live()) snapshot = stored;
    } catch {
      // Never overwrite unreadable private state by treating it as absent.
      unavailable = true;
    }
  }

  function project(next = snapshot, completed = result) {
    if (!live()) return {};
    const reading = !completed && transfer?.requestId;
    const phase = reading ? "refreshing" : !completed && transfer ? "reviewing" : declined ? "declined" : "idle";
    const site = unavailable ? "unavailable" : allowed ? "allowed" : "required";
    return {
      resourceReview:{version:1, sources:[{sourceId, url, phase, ...(reading && {requestId:reading})}]},
      resourceRecords:{version:1, entries:[{sourceId, url, site, snapshot:next ?? null, ...completed}]},
    };
  }
  function current(op) {
    return op === transfer && !op.controller.signal.aborted && !unavailable && live();
  }
  async function recheck(op) {
    if (!current(op)) throw Error("Subscription expired");
    // Check the directory last. A changed catalog must retire this exact
    // binding, even if an identical address is registered again.
    op.reconcile = true;
    if (!exact(await host.restore(MAX_SNAPSHOT), snapshot) ||
        !exact(await host.directory(), catalog)) throw Error("Subscription changed");
    op.reconcile = false;
    if (!current(op)) throw Error("Subscription expired");
  }
  function schedule(op, promise) {
    op.outcome = null;
    void promise.catch(() => ({failed:true})).then(outcome => {
      if (op !== transfer || host.signal.aborted) return;
      op.outcome = outcome;
      host.wake();
    });
  }

  // A VM can request a review. Only the trusted page can approve it, and
  // another physical press plus confirmation is required for every GET.
  function handle(action, events, gesture) {
    if (!live() || unavailable || action.sourceId !== sourceId || events.length !== 1) return;
    const event = events[0];
    const siteChange = action.action === "review_subscription_site";
    const cancel = action.action === "cancel_subscription_refresh";
    const suffix = cancel ? "cancel" : siteChange ? "site" : "review";
    if (event.phase !== "target" || event.origin_node_id != null || event.event_type !== "click" ||
        event.public_id !== "reader-online-" + sourceId + "-" + suffix ||
        Object.keys(action).length !== (siteChange || cancel ? 3 : 2)) return;
    if (cancel) {
      if (!transfer?.requestId || action.requestId !== transfer.requestId || !gesture?.()) return;
      result = {requestId:transfer.requestId, result:"cancelled"};
      transfer.controller.abort();
      transfer = undefined;
      return;
    }
    if (transfer || (siteChange ? action.allow !== !allowed :
        action.action !== "review_subscription" || !allowed) || !gesture?.()) return;
    declined = false;
    result = undefined;
    if (siteChange && !action.allow) {
      allowed = false;
      return;
    }
    const op = transfer = {controller:new AbortController(), siteChange};
    schedule(op, site.ask(siteChange, op.controller.signal).then(approved => ({approved})));
  }

  async function read(op) {
    await recheck(op);
    if (!allowed || !current(op)) throw Error("Access retired");
    const signal = op.controller.signal;
    const text = await site.read(signal);
    if (!current(op)) throw Error("Request retired");
    const articles = await host.parse(text, signal);
    return {articles};
  }
  async function deliver(op, articles) {
    await recheck(op);
    if (!current(op) || !allowed) throw Error("Access changed");
    const stories = articles.map(({id, title, pages}) => ({id, title, text:pages.join("")}));
    const requestId = op.requestId;
    const next = await host.prepare({sourceId, url, requestId, document:{stories}});
    const success = {requestId, result:"succeeded"};
    if (!current(op) || !validSnapshot(next, url) || next.revision !== (snapshot?.revision ?? 0) + 1 ||
        !exact(next.articles, articles) || !host.fits(project(next, success))) throw Error("Invalid Reader reply");
    const guard = () => current(op) && allowed;
    // Storage may already have committed when the caller loses its grant
    // or read-back fails. Reconcile locally, never repeat the GET on failure.
    op.reconcile = true;
    await host.commit(snapshot, next, MAX_SNAPSHOT, guard, value => exact(value, catalog));
    if (!guard() || !exact(await host.restore(MAX_SNAPSHOT), next) ||
        !exact(await host.directory(), catalog) || !guard()) throw Error("Save unconfirmed");
    op.reconcile = false;
    snapshot = next;
    result = success;
  }

  async function poll() {
    const op = transfer;
    if (!op?.outcome) return false;
    const outcome = op.outcome;
    if (!current(op)) {
      // A hidden page can cancel between a failed preflight and this turn.
      // Do not keep the stale grant just because the cancellation won.
      if (op.reconcile && !host.signal.aborted) {
        retire();
        await host.reload();
      } else if (!live()) retire();
      else {
        if (op.requestId) result = {requestId:op.requestId, result:"cancelled"};
        else declined = true;
        transfer = undefined;
      }
      return true;
    }
    try {
      if (op.requestId) {
        if (outcome.failed) throw Error("Read failed");
        await deliver(op, outcome.articles);
      } else if (!outcome.approved) {
        declined = true;
      } else if (op.siteChange) {
        await recheck(op);
        if (current(op)) allowed = true;
      } else {
        op.requestId = crypto.randomUUID();
        // Do not start a transfer if its cancel control cannot be published.
        if (!host.fits(project())) throw Error("Subscription view too large");
        schedule(op, read(op));
        return true;
      }
    } catch {
      if (op.reconcile && op === transfer && !host.signal.aborted) {
        retire();
        await host.reload();
        return true;
      }
      if (op.requestId) result = {requestId:op.requestId, result:"failed"};
      else declined = true;
    }
    if (op === transfer) {
      transfer = undefined;
      op.controller.abort();
    }
    return true;
  }

  return {sync, project, poll, handle, close:retire, get busy() { return !!transfer; }};
}
