# L0 UI spikes

Two throwaway prototypes of the same screen (sidebar, hero with a Play button, server cards, task bar with a simulated download) used to choose the launcher UI stack. They are not product code and will be removed once the stack is chosen.

| Folder | Stack | Build |
| --- | --- | --- |
| `freya/` | Rust + [Freya](https://freyaui.dev) 0.5 (Skia, no webview) | `cargo build --release` |
| `tauri-svelte/` | Tauri 2 + Svelte 5 (system webview) | `npm install` then `npx tauri build --no-bundle` |

Measure a built executable on Windows (copy it out of `target/` first so the next build is not locked):

```powershell
pwsh -File spikes/measure.ps1 -Exe <path-to-exe>
```
