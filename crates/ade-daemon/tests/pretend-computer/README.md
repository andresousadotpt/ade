# A pretend computer

Programs for the tests of an installation over SSH, in the place of `ssh`, `systemctl`, `loginctl`, `launchctl`, `tailscale` and a few others. With this folder first in `PATH`, `ssh` runs each command on this computer, with `PRETEND_HOME` as the home folder. So no test ever reaches the real ones.

| Variable | What it does |
| --- | --- |
| `PRETEND_HOME` | The home folder of the other computer |
| `PRETEND_PORT` | The port of its server |
| `PRETEND_SYSTEM` | What `uname -s` says. Without it, `Linux` |
| `PRETEND_TAILNET` | A file with what `tailscale status --json` says. Without it, Tailscale is stopped |
| `PRETEND_NO_LINGER` | Only an administrator may let a service go on without a sign-in |

The names of hosts that don't work: `unknown-key`, `changed-key`, `password`, `nobody`, `silent`.
