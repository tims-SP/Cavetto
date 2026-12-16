# Interactive Runner SSH Debug Guide (Tailscale + Native OpenSSH)

> **Status:** Current operational guide; workflow source remains authoritative for exact inputs.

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
  - `none`: starts SSH without project preparation. Prefer this when checkout, patching, dependency setup, HBC or any pre-build step might itself fail; reproduce that preparation over SSH so the failed environment remains available.
  - `zed_hbc`: prepares the pinned GPUI source and Rust/Node environment, applies the Apple patches where applicable, builds JS and the `compile-hbc` binary before opening SSH. Use when these preparation steps are known to work and the failing step is later.
  - `target_ready`: prepares target dependencies, HBC and the Dev CLI/Host before opening SSH; also pre-boots an available iOS simulator on macOS or installs Linux GUI dependencies. Use for live runtime diagnosis only when that build is expected to succeed.
- `timeout_minutes`: `1`–`180` (default `45`).

Preparation runs **before** Tailscale/sshd; if it fails, there is no live session to attach to. Select a less prepared mode rather than repeating the same failing dispatch. Use the failing branch/tag and verify its commit on the runner. See the actual workflow for current setup and target commands; use the same failing command and environment for independent verification.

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
