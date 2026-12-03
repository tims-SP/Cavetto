# Interactive Runner SSH Debug Guide (Tailscale + Native OpenSSH)

This workflow lets you or another session attach live over SSH to clean GitHub Actions runners (`macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, `windows-latest`) using [`.github/workflows/ssh-debug.yml`](../.github/workflows/ssh-debug.yml).

---

## 1. Prerequisites & Security Model

1. **Repository Secret**: `TS_API_KEY` must exist in repository GitHub Secrets (`gh secret set TS_API_KEY`). The workflow uses it at runtime to mint a **single-use, ephemeral, preauthorized** Tailscale authkey via `POST /api/v2/tailnet/-/keys` and never saves the API key or authkey to disk/git.
2. **Public-Key-Only `sshd` (Option A for Ephemeral Containers)**:
   - Password and keyboard-interactive authentication are disabled on every runner.
   - Authorized keys are collected in order from:
     1. `workflow_dispatch` input `ssh_public_key` (**recommended for disposable containers/devboxes**)
     2. `secrets.SSH_PUBLIC_KEY` (optional fallback)
     3. `https://github.com/<github.actor>.keys`

---

## 2. Launching a Debug Session (`workflow_dispatch`)

From an ephemeral container or laptop, generate a throwaway keypair (or reuse your local `~/.ssh/id_ed25519.pub`) and pass the public key explicitly:

```bash
ssh-keygen -t ed25519 -N "" -f ~/.ssh/id_debug -C "ci-ssh-debug"

gh workflow run ssh-debug.yml --ref main \
  -f runner=macos-15 \
  -f prep_mode=target_ready \
  -f timeout_minutes=45 \
  -f ssh_public_key="$(cat ~/.ssh/id_debug.pub)" \
  -f note="ios-diag"
```

### Parameter Reference
- `runner`: `macos-15` | `ubuntu-24.04` | `ubuntu-24.04-arm` | `windows-latest`
- `prep_mode`:
  - `none` (~25–45 s startup): immediately installs Tailscale + starts `sshd` (best for quick OS/SSH diagnostics).
  - `zed_hbc` (cached ~2–4 m): checks out `.zed-source` (`v1.30.2`), sets up Node 22 + Rust `1.98.1` with `Swatinem/rust-cache@v2`, patches Apple sources, builds JS bundles + native spike.
  - `target_ready`: same as `zed_hbc`, plus adds `aarch64-apple-ios-sim` / `aarch64-apple-darwin` & pre-boots an iOS Simulator on `macos-15`, or installs X11/Wayland/Vulkan/Xvfb dev headers on Linux.
- `timeout_minutes`: `1`–`180` (default `45`).

Check the run log until `Hold interactive SSH debug session` prints:

```text
Tailscale OpenSSH debug session READY
Tailscale: 100.x.x.x
Connect:   ssh runner@100.x.x.x   (or runneradmin@100.x.x.x on Windows)
```

---

## 3. Connecting from Your Client

### Case A: Laptop / VM already on the same Tailnet
```bash
ssh -i ~/.ssh/id_debug runner@100.x.x.x
```
*(Use `runneradmin@100.x.x.x` on `windows-latest`.)*

### Case B: Rootless / Container Environment (No `/dev/net/tun`)
Use Tailscale's static Linux tarball in userspace-networking mode and `tailscale nc` as the SSH `ProxyCommand` (no `root` or external `netcat` required):

```bash
mkdir -p /tmp/ts-client /tmp/ts-state
curl -fsSL "https://pkgs.tailscale.com/stable/tailscale_1.80.3_amd64.tgz" \
  | tar -xz -C /tmp/ts-client --strip-components=1

/tmp/ts-client/tailscaled \
  --tun=userspace-networking \
  --statedir=/tmp/ts-state \
  --socket=/tmp/ts.sock \
  --socks5-server=localhost:1055 \
  --outbound-http-proxy-listen=localhost:1055 &

# Authenticate this client container to the same tailnet with an ephemeral authkey
/tmp/ts-client/tailscale --socket=/tmp/ts.sock up \
  --authkey="<ephemeral-ts-authkey>" \
  --hostname="debug-client"

# Connect through the userspace socket directly
ssh -i ~/.ssh/id_debug \
  -o StrictHostKeyChecking=no \
  -o ProxyCommand="/tmp/ts-client/tailscale --socket=/tmp/ts.sock nc %h %p" \
  runner@100.x.x.x
```

---

## 4. Platform Gotchas & Graceful Shutdown

1. **Always exit via `STOP_DEBUG` instead of cancelling the GitHub run** (unless aborting an emergency):
   - **macOS / Linux** (`runner`):
     ```bash
     touch ~/STOP_DEBUG
     ```
   - **Windows** (`runneradmin`, default OpenSSH shell `cmd.exe`):
     ```cmd
     type nul > %USERPROFILE%\STOP_DEBUG
     ```
   - Exiting cleanly (`exit 0`) ensures GitHub Actions executes `Post` steps (`Swatinem/rust-cache@v2`, Tailscale client cache, and clean tailnet node logout).
2. **macOS Tailscale DNS note**: The workflow already runs `sudo networksetup -setdnsservers Ethernet Empty || true` right after `tailscale up` so `cargo`, `git`, and `curl` continue resolving `github.com` / `crates.io` normally over SSH.
3. **Cleanup on container side after debugging**:
   ```bash
   /tmp/ts-client/tailscale --socket=/tmp/ts.sock logout || true
   rm -rf /tmp/ts-client /tmp/ts-state /tmp/ts.sock ~/.ssh/id_debug ~/.ssh/id_debug.pub
   ```
4. **Never commit** `TS_API_KEY`, ephemeral authkeys, private keys, or temporary debugging scaffolds into the repository.
