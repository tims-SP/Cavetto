// @ts-check
// Spec: docs/specs/capability-and-platform.md, FTR-ECO-003

/** @param {MouseEvent} event */
function direct(event) {
  return event.isTrusted && event.button === 0 && !event.defaultPrevented &&
    event.target === event.currentTarget && document.visibilityState === "visible" &&
    navigator.userActivation?.isActive;
}

/** @param {string} label */
function button(label) {
  const control = document.createElement("button");
  control.type = "button";
  control.textContent = label;
  return control;
}

/**
 * Host-only destination consent. Recheck current for each save and respect
 * its abort signal. Dispose before removing the slot or replacing the setting.
 * The provider still owns permissions and all file data.
 * @param {HTMLElement} parent Dedicated host slot in the top-level document.
 * @param {unknown} site Trusted local deployment setting only, e.g. {webdav: "/dav/"}.
 * @param {() => void} [changed] Invalidate the host's destination choices.
 */
export function mountSaveLocation(parent, site, changed = () => {}) {
  if (!site || typeof site !== "object" || Object.getPrototypeOf(site) !== Object.prototype ||
      Reflect.ownKeys(site).length !== 1 || Object.getOwnPropertyDescriptor(site, "webdav")?.value !== "/dav/" ||
      self !== top || !isSecureContext || !["https:", "http:"].includes(location.protocol) ||
      parent.ownerDocument !== document || !parent.isConnected) return null;

  const url = location.origin + "/dav/";
  const lifetime = new AbortController();
  const {signal} = lifetime;
  const panel = document.createElement("section");
  panel.style.cssText = "padding:1rem;overflow-wrap:anywhere";
  panel.addEventListener("keydown", key => key.stopPropagation());
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  status.style.cssText = "margin:0 0 .75rem;white-space:pre-line";
  const action = button("");
  panel.append(status, action);
  parent.append(panel);

  /** @type {AbortController | null} */
  let access = null;

  /** @param {AbortController | null} next */
  function update(next) {
    const previous = access;
    access = next;
    status.textContent = (access ? "Allowed in this tab" : "Not authorized") + "\n" + url;
    action.textContent = access ? "Revoke WebDAV access" : "Choose WebDAV folder";
    previous?.abort();
    if (previous !== next) changed();
  }

  action.addEventListener("click", event => {
    if (!direct(event) || !panel.isConnected) return;
    toggle();
  }, {signal});

  function toggle() {
    if (signal.aborted || !panel.isConnected || panel.querySelector("dialog[open]")) return;
    if (access) return update(null);

    const dialog = document.createElement("dialog");
    dialog.setAttribute("aria-label", "WebDAV save location");
    dialog.style.cssText = "color:inherit;background:#272926;border:1px solid #565a55;" +
      "border-radius:1rem;width:min(26rem,80vw);padding:1.25rem;overflow-wrap:anywhere";
    const title = document.createElement("strong");
    title.textContent = "Allow saves to this WebDAV folder?";
    const folder = document.createElement("p");
    folder.textContent = url;
    const note = document.createElement("p");
    note.textContent = "Files you choose to save here will be sent to this site. Access ends when you reload or close this tab.";
    const cancel = button("Cancel");
    cancel.autofocus = true;
    cancel.style.cssText = "color:inherit;background:#484b46";
    const allow = button("Allow for this tab");
    const controls = document.createElement("footer");
    controls.style.cssText = "display:flex;flex-wrap:wrap;gap:.75rem;justify-content:end";
    controls.append(cancel, allow);
    dialog.append(title, folder, note, controls);
    dialog.addEventListener("close", () => dialog.remove(), {once:true});
    cancel.addEventListener("click", () => dialog.close());
    allow.addEventListener("click", click => {
      if (!direct(click) || signal.aborted || !dialog.matches(":modal") || !panel.contains(dialog)) return;
      dialog.close();
      if (!signal.aborted && panel.isConnected) update(new AbortController());
    });
    panel.append(dialog);
    dialog.showModal();
  }

  function dispose() {
    lifetime.abort();
    panel.remove();
    update(null);
  }
  window.addEventListener("pagehide", dispose, {signal});
  window.addEventListener("runepanic", dispose, {signal});
  update(null);
  return Object.freeze({
    get current() {
      return access && panel.isConnected ? Object.freeze({url, signal:access.signal}) : null;
    },
    // A Rune button can use the same dialog via a claimed physical event.
    /** @param {() => boolean} gesture */
    request(gesture) {
      if (gesture?.() === true) toggle();
    },
    dispose,
  });
}
