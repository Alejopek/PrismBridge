# Configuration

PrismBridge reads `${XDG_CONFIG_HOME:-~/.config}/prismbridge/config.toml`. The file is optional, contains no secrets, and unknown keys are rejected (`deny_unknown_fields`).

Keys use `kebab-case`.

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `name` | string | `"Prism on <hostname>"` (or `"PrismBridge"` if `/proc/sys/kernel/hostname` cannot be read) | Name the phone shows for this computer, truncated to 40 characters. Aeri shows the phone's own name, and this one until a phone is paired. |
| `aeri` | socket address (`IP:port`) | unset | Explicit address for Aeri. When unset, PrismBridge tries `127.0.0.1:26541` and then any `_aeri._tcp.local.` service found via mDNS. |
| `phone` | IP address | unset | Explicit IP address of the phone, for networks where mDNS discovery does not work. |
| `interfaces` | list of strings | `[]` | Network interfaces to use for mDNS and incoming phone connections. When empty, all non-loopback interfaces except container/VM prefixes (`docker`, `veth`, `br-`, `virbr`, `vmnet`, `podman`, `lxc`) are used. |
| `no-keyring` | boolean | `false` | When `true`, store pairing keys in `${XDG_STATE_HOME:-~/.local/state}/prismbridge/pairings.json` (mode `0600`) even if `secret-tool` is available. |
| `log` | string | unset (`info`) | Log level: `error`, `warn`, `info`, `debug`, or `off`. |

## Example

```toml
name = "Desk"
phone = "192.168.1.20"
interfaces = ["wlan0"]
no-keyring = false
log = "info"
```

## Runtime paths

- **Socket:** `$XDG_RUNTIME_DIR/prismbridge.sock` (mode `0600`). `$XDG_RUNTIME_DIR` must be set.
- **Settings:** `${XDG_CONFIG_HOME:-~/.config}/prismbridge/config.toml`.
- **Pairings (file fallback):** `${XDG_STATE_HOME:-~/.local/state}/prismbridge/pairings.json` (mode `0600`).
- **Pairings (keyring):** `secret-tool` entry labeled `PrismBridge pairings` with attributes `application=prismbridge` and `type=pairings`.

If `secret-tool` is not installed, pairing keys fall back to `pairings.json`. If the keyring stores a copy successfully, any existing `pairings.json` is removed so only one copy exists.

Changes to `config.toml` take effect after restarting the daemon:

```sh
systemctl --user restart prismbridge.service
```
