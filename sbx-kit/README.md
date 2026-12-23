# Saydo kit for Docker Sandboxes

A local `sbx` workload kit that runs the Saydo web UI inside a sandbox. The primary workspace becomes the Saydo folder, and the UI listens on container port 8787.

## Get the Linux binary

The kit copies a Linux `saydo` binary that sits next to `saydo.dockerfile` (ignored by git). Either download `saydo-<tag>-linux-x64.tar.gz` from the [latest GitHub release](https://github.com/HayderHekmat/saydo/releases/latest) and extract `saydo` into `sbx-kit/saydo/saydo`, or build it in WSL (Ubuntu 24.04, glibc 2.39; the sandbox template is Debian trixie):

```sh
cargo build --release -p saydo-cli --target-dir /root/target-sbx
cp /root/target-sbx/release/saydo sbx-kit/saydo/saydo
```

## Run

```powershell
sbx login
$token = "choose-at-least-16-chars"
sbx run -d --name saydo-a --publish 18787:8787 ./sbx-kit/saydo C:\work\project-a --kit-arg saydo.token=$token
sbx run -d --name saydo-b --publish 18788:8787 ./sbx-kit/saydo C:\work\project-b --kit-arg saydo.token=$token
```

Open `http://127.0.0.1:18787/?token=<token>` once; the browser keeps the login.

- One sandbox runs one Saydo, on its primary workspace. For several projects, use one sandbox per folder. Alternatively, mount the other folders as extra workspaces and set a team's **Works in** to one of them (branch `saydo-team-folders`).
- A team's folder must be writable, because Saydo writes `.saydo/` there, so a `:ro` workspace cannot be one. Agents read only inside their team's folder; to let them read a `:ro` workspace, mount it inside that folder (`PATH:TARGET:ro`). Not tried in a sandbox yet.
- One Saydo runs as many teams as you create (`/api/teams`). Each team has its own room.
- A kit edit only applies to a new sandbox name. Restarting an existing sandbox does not pick it up.
- Saydo binds `0.0.0.0` inside the sandbox, so remote access is on and every request needs the token. The host side of the port is published on loopback.

## Check

The check runs against running UIs. It needs no API key, because it runs in demo mode:

```powershell
node sbx-kit/test.mjs $token - http://127.0.0.1:18787 http://127.0.0.1:18788
```

For each UI, the check:
- confirms a request without the token is refused;
- creates two teams;
- sends a message to both team rooms at once;
- confirms each UI is on its own folder.

Pass a folder path inside the sandbox instead of `-` to also switch the first UI to that folder and back.
