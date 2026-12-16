# WindowsFall Distribution Plan (Plain-Words Guide)

> **WindowsFall** is an **unofficial** Windows edition of [Freefall](https://github.com/walidboulanouar/freefall) by `walidboulanouar` (MIT licensed). The original `LICENSE` stays intact, and upstream source (`app/`, `src/freefall/`, `protocol/`) stays untouched — the Windows EXE is built from this same repository.

**Goal:** Let friends download one file, double-click it, see a round blue icon in the bottom-right taskbar (tray), use push-to-talk, press `Esc` twice or click `Quit` to stop everything, and click it again anytime to restart — just like the Mac menu-bar app.

> **Status:** Planning document only. Nothing in this plan has been coded yet.

---

## Short Telugu Summary (తెలుగు సారాంశం)

**లక్ష్యం:** మీ స్నేహితులు WindowsFall ను ఒకే ఒక ఫైల్‌గా డౌన్‌లోడ్ చేసి, డబుల్-క్లిక్ చేయగానే టాస్క్‌బార్ (కుడివైపు కింద) లో నీలం రంగు ఐకాన్ కనిపించేలా చేయడం. `Quit` నొక్కితే లేదా `Esc` రెండుసార్లు నొక్కితే అన్నీ ఆగిపోతాయి. మళ్లీ ఐకాన్ నొక్కితే మొదలవుతుంది.

- **ఈరోజు ఉన్నవి:** ట్రే ఐకాన్, ఆటోమేటిక్ బ్రెయిన్ స్టార్ట్/స్టాప్, `Ctrl+Space` పుష్-టు-టాక్ డిటెక్షన్, WASAPI మైక్రోఫోన్, సేఫ్ `open`, API కీలు (Credential Manager), Demo మోడ్.
- **తర్వాత చేయవలసినవి:** నల్లని కన్సోల్ విండో లేని GUI బిల్డ్, సాధారణ మొదటి-సారి సెటప్ విండో (మోడల్/API కీ/సమ్మతి), Python తో కలిపిన **per-user** (అడ్మిన్ అవసరం లేని) ఇన్‌స్టాలర్ లేదా పోర్టబుల్ ZIP, Windows-only GitHub రిలీజ్ వర్క్‌ఫ్లో.
- **నమ్మకం (SmartScreen / యాంటీవైరస్):** సైన్ చేయని యాప్‌కు Windows హెచ్చరిక చూపించవచ్చు. ఓపెన్ సోర్స్ కోసం **SignPath Foundation** (ఉచితం, అర్హత షరతులతో) లేదా **Certum Open Source** (~€25/సంవత్సరం) చూడవచ్చు.
- **సూచించిన క్రమం:** ముందు **M9-mini** (పాప్అప్ + కీ/మోడల్ సెట్టింగ్స్ + Quit) → **early M13** (ఫ్రెండ్స్ బీటా ఇన్‌స్టాలర్) → తర్వాత M6, M7, M8, పూర్తి M9, M10–M14. (`M7` మరియు `M13` ముందు అప్‌స్ట్రీమ్ సింక్ రివ్యూ తప్పనిసరి.)

---

## 1. End-User Journey (Step by Step)

| Step | What your friend does | Exists today? | What is missing |
|---|---|---|---|
| 1. Download | Downloads `WindowsFall-windows-x64.msi` (or `WindowsFall-0.1.0-x64.msi` / `WindowsFall-portable-x64.zip`) + `SHA256SUMS` from your fork's GitHub Releases page | **Partial** (portable zip script & `build-msi.ps1` exist; MSI & public release not yet run) | Public Windows-only draft release & tested MSI |
| 2. Install | Double-clicks the installer; Start-menu shortcut appears | **Partial** (`WindowsFall.wxs` exists, `perMachine` only) | Switch to `perUser` (no admin prompt), optional Desktop shortcut, WiX UI screens |
| 3. First run | Clicks **WindowsFall** icon; round blue icon appears in taskbar tray (no black console window) | **Partial** (tray icon exists, but black console flashes & no default `tray` mode) | GUI-subsystem build + no-args launch = `tray` |
| 4. Pick model / enter key | Picks **Demo** (free, no key), **Local Ollama** (free, on PC), or a cloud provider (`OpenAI`, `Gemini`, `Anthropic`, `OpenRouter`, `DeepSeek`) and pastes their own key into a hidden box | **CLI only** (`windowsfall keys set NAME`) | Simple Settings / first-run window (M9) |
| 5. Consent | Reads plain list of what leaves their PC and clicks **Accept** (nothing sent before this) | **CLI only** (`windowsfall consent accept`) | Visual first-run consent window (M9) |
| 6. Use push-to-talk | Holds `Ctrl+Space`, speaks, releases (or types in a small box) | **Partial** (WASAPI + `Ctrl+Space` hook work; WAV pipeline works) | Live mic streaming from tray into the brain session (M9) |
| 7. Stop fast | Presses **`Esc` twice** within 1 second (or right-clicks tray → **Stop**) | **Yes** (works even if the brain hangs) | Floating pill showing "Stopped" (M7/M10) |
| 8. Quit | Right-clicks tray → **Quit**; both the tray icon and its Python brain close cleanly | **Yes** (Job Object guarantees zero leftovers) | None |
| 9. Uninstall | Windows **Settings → Apps → Installed apps → WindowsFall → Uninstall** (removes app, offers to remove saved keys/data) | **Partial** (WiX removes files & shortcut) | Clean removal test on a fresh VM + data/key cleanup note |

---

## 2. Making the EXE Behave Like the Mac App

Today `windowsfall.exe` is a **Console** program (`subsystem=Console (3)`): double-clicking it flashes a black window, fails because no arguments were passed, and closes.

How to fix it cleanly (no changes to `app/`, `src/freefall/`, or `protocol/`):
1. **No black console window:** Compile the main app with `#![cfg_attr(windows, windows_subsystem = "windows")]` so double-clicking opens only the tray icon.
2. **No-arguments launch = tray:** When launched with zero arguments, start `tray` mode automatically (keeping `--fake`, `keys`, `consent`, `audio`, `open` working when passed explicitly).
3. **Keep CLI commands working — two clean options:**
   - **Option A (recommended): two small binaries in the same folder** — `WindowsFall.exe` (windowed GUI, no black window ever) and `windowsfall-cli.exe` (console tool for power users & automated tests). Both share the exact same Rust library.
   - **Option B: single binary with `AttachConsole(ATTACH_PARENT_PROCESS)`** — works from an existing PowerShell prompt, though PowerShell does not always wait for GUI-subsystem programs cleanly and redirected pipes (`|`, `>`) can be quirky.
4. **Quit stops the brain:** Already works today via the Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
5. **Second launch activates the first instance:** Today a second launch prints "already running" and exits `1`. With a tiny named event/window message (`WM_APP`), launching WindowsFall again can pop open the popover/status window instead of showing an error.
6. **Optional launch at login:** Off by default. A checkbox in Settings adds/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WindowsFall` (current user only, no admin needed, read live from the registry in M11).

---

## 3. Installer Plan (No Admin Rights if Possible)

Our current [WindowsFall.wxs](file:///D:/wf/clients/windows/packaging/WindowsFall.wxs) uses `Scope="perMachine"`, which installs into `C:\Program Files\WindowsFall` and **triggers a Windows UAC Administrator prompt**.

| Option | Admin prompt? | Where it installs | Pros | Cons |
|---|---|---|---|---|
| **Per-user MSI** (`Scope="perUser"`, recommended for friends beta) | **No** | `%LOCALAPPDATA%\Programs\WindowsFall` | Easy for non-technical friends; clean Add/Remove Programs entry; auto-upgrades | Installs for that Windows user only (fine for home PCs) |
| **Per-machine MSI** (current `WindowsFall.wxs`) | **Yes** (UAC) | `C:\Program Files\WindowsFall` | Shared across all users on one PC | Scares friends with admin prompt; harder to test without admin |
| **Portable ZIP** (good extra option) | **No** | Any folder the user unzips | Zero installer; easy to delete; great for testers | No Start-menu entry or automatic Uninstall button; manual updates |

**Checklist every build must pass before giving to friends:**
- Bundled standalone CPython + pinned brain wheels inside `brain\python\` (so friends never install Python, Git, or Rust).
- Clean uninstall removes app files, Start-menu shortcut, and `PATH` entry (and documents how to remove saved keys/data in `%LOCALAPPDATA%\WindowsFall`).
- **No build-machine paths or Windows username leaked:** `build-msi.ps1` line 41 already sets `--remap-path-prefix` and lines 86–107 fail the build if your checkout/cargo-home path appears in WindowsFall's own files.
- **Bug to fix in M13:** `build-msi.ps1` line 45 currently hardcodes `clients\target\release\windowsfall.exe` and ignores `CARGO_TARGET_DIR` (like `C:\ft`). Fix it to read `$env:CARGO_TARGET_DIR` if set.

---

## 4. Release Process on Your Fork (Windows-Only)

The existing [.github/workflows/release.yml](file:///D:/wf/.github/workflows/release.yml) builds **3 platforms** (`dmg` on macOS, `appimage` on Linux, `msi` on Windows). For your fork, add a tiny **Windows-only** workflow (or trigger only the `msi` + `draft-release` jobs — no macOS/Linux runner minutes wasted, never touches `upstream`):

1. Trigger on tags like `wf-v0.1.0` (or `v*`) pushed to **your fork** (`origin`).
2. Builds `WindowsFall-<version>-x64.msi` (and optional portable `WindowsFall-<version>-x64.zip`).
3. Generates **`SHA256SUMS`** and GitHub build provenance attestation.
4. Saves everything as a **DRAFT release** (never auto-publishes until you click Publish).

**Two repository variables required in GitHub (already referenced by `release.yml:144`):**
- `FREEFALL_PY_URL` — direct HTTPS link to a pinned `python-build-standalone` `x86_64-pc-windows-msvc` `install_only` `.tar.gz` archive (Python 3.12).
- `FREEFALL_PY_SHA256` — the exact 64-character SHA-256 fingerprint of that archive (`build-msi.ps1` refuses to extract if even 1 byte differs).

**How you set them in GitHub:**
1. Open your fork → **Settings** → **Secrets and variables** → **Actions** → **Variables** tab.
2. Click **New repository variable** → add `FREEFALL_PY_URL`, then add `FREEFALL_PY_SHA256`.

*(No API keys are ever put in GitHub variables or inside the installer.)*

---

## 5. Trust: SmartScreen, Antivirus, and Code Signing

### Why Windows warns today
- **SmartScreen:** An unsigned EXE downloaded from the internet gets a blue *"Windows protected your PC"* popup (*More info → Run anyway*).
- **Antivirus false positives:** Because WindowsFall listens for global shortcuts (`Ctrl+Space`, `Esc` twice) and sends mouse/keyboard input in Drive mode, some antivirus engines occasionally flag unsigned input tools. **Never tell friends to turn off Microsoft Defender.**

### Code-signing options (researched; prices/rules checked Dec 2026)

| Option | Cost | Rules / Limits | What I could NOT verify |
|---|---|---|---|
| **Unsigned + SHA-256** (fine for close friends beta) | **$0** | SmartScreen popup appears until reputation builds | Whether a given release triggers any AV heuristic |
| **SignPath Foundation** | **$0** (free for qualifying OSS) | OSI-approved license (MIT qualifies), no dual/commercial license, no proprietary code, active repo, **already has public releases**, clear docs; certificate lists **SignPath Foundation** as publisher; builds run via approved CI | **Not verified by me:** whether SignPath approves an *unofficial fork* rather than upstream, and current review wait time |
| **Microsoft Artifact Signing** *(formerly Azure Trusted Signing)* | **$9.99/mo** Basic (5,000 signs/mo) or **$99.99/mo** Premium | Cloud HSM (no USB token), Entra Verified ID + photo ID + selfie, paid Azure account. **Individual developers restricted mainly to US & Canada** | **Not verified by me:** whether individual sign-ups in **India** are supported (Microsoft docs restrict individual developers mainly to US/Canada; outside requires an organization) |
| **Certum Open Source Code Signing** | From **~€25/year** net (base/renewal; higher first year if buying a physical card/token instead of cloud SimplySign) | Strictly for open-source code; certificate names you as "Open Source Developer" | Exact shipping cost / local tax to your region |

### Short note you can send your friends (SHA-256 check)
> Before running `WindowsFall-windows-x64.msi` (or `WindowsFall-portable-x64.zip`), open PowerShell in your Downloads folder and run:
> ```powershell
> Get-FileHash .\WindowsFall-windows-x64.msi -Algorithm SHA256
> ```
> Compare the printed code with the matching line in `SHA256SUMS` on my GitHub Releases page. If even one letter is different, delete the file and do not run it. Never turn off Windows Defender.

---

## 6. Safety for a Friends Beta

- **Dry-run by default:** Fresh installs start in **Dry-run** (plans actions, clicks/types nothing) with the **Demo** model (no key, no internet).
- **Consent gate on first run:** Nothing (no screenshot, no microphone audio, no app text) leaves their PC until they read the plain disclosure and click **Accept**.
- **Visible indicator whenever capturing:** Windows shows its yellow capture border and microphone tray icon; WindowsFall changes its tray icon (and later floating pill) to **Listening / Acting**.
- **What is logged locally vs never logged:**
  - *Logged locally (rotated, 2 MiB cap, user-only folder):* startup/crash errors, state transitions, timing, **redacted** text (`[redacted]` replaces key/token shapes).
  - *Never logged or saved to disk:* screenshots, microphone audio, API keys, password field values.
- **Plain statement of what WindowsFall can do to their PC:**
  - *"In Dry-run, WindowsFall only shows what it would do. In Background mode, it can type or click inside the app you picked without moving your mouse. In Drive mode (off by default, requires extra consent), it can move your mouse and press keys like you can. It never asks for Administrator rights, never reads password fields, and pressing **Esc twice within 1 second** stops it right away."*

---

## 7. Friend-Facing README Section: "Install in 3 Steps"

*(Draft for future M13 release — do not publish as downloadable yet because no MSI has been built.)*

### English — Install in 3 Steps
> **WindowsFall** is an **unofficial** Windows edition of [Freefall](https://github.com/walidboulanouar/freefall) by `walidboulanouar` (MIT licensed).

1. **Download & check:** Download `WindowsFall-windows-x64.msi` (or `WindowsFall-portable-x64.zip`) and `SHA256SUMS` from the Releases page. Check the fingerprint with `Get-FileHash .\WindowsFall-windows-x64.msi -Algorithm SHA256`.
2. **Install & open:** Double-click the installer (if Windows shows a SmartScreen note on an unsigned beta build, click **More info → Run anyway** only after checking the SHA-256). Open **WindowsFall** from the Start menu and look for the blue falling-cursor icon in the bottom-right taskbar (or under the **`^`** arrow).
3. **Choose a model & talk:** Pick **Demo** (free, offline) or enter your own API key (saved in Windows Credential Manager), accept the privacy notice, then hold **`Ctrl+Space`** to talk. Press **`Esc` twice** anytime to stop, or right-click the tray icon → **Quit**.

### తెలుగు — 3 సులభమైన దశల్లో ఇన్‌స్టాల్ చేయండి
> **WindowsFall** అనేది `walidboulanouar` రూపొందించిన [Freefall](https://github.com/walidboulanouar/freefall) (MIT లైసెన్స్) యొక్క **అనధికారిక** Windows రూపం.

1. **డౌన్‌లోడ్ చేసి తనిఖీ చేయండి:** Releases పేజీ నుండి `WindowsFall-windows-x64.msi` (లేదా `WindowsFall-portable-x64.zip`) మరియు `SHA256SUMS` డౌన్‌లోడ్ చేయండి. PowerShell లో `Get-FileHash .\WindowsFall-windows-x64.msi -Algorithm SHA256` రన్ చేసి కోడ్ సరిపోతుందో చూడండి.
2. **ఇన్‌స్టాల్ చేసి తెరవండి:** ఇన్‌స్టాలర్‌ను డబుల్-క్లిక్ చేయండి (సైన్ చేయని బీటా బిల్డ్‌కు SmartScreen హెచ్చరిక వస్తే, SHA-256 సరిపోయిన తర్వాతే **More info → Run anyway** క్లిక్ చేయండి). Start menu నుండి **WindowsFall** తెరిచి, టాస్క్‌బార్ కుడివైపు కింద (లేదా **`^`** బాణం కింద) నీలం రంగు ఐకాన్ చూడండి.
3. **మోడల్ ఎంచుకుని మాట్లాడండి:** **Demo** (ఉచితం, ఆఫ్‌లైన్) ఎంచుకోండి లేదా మీ స్వంత API కీ ఇవ్వండి (Windows Credential Manager లో భద్రంగా ఉంటుంది). ప్రైవసీ నోటీసు అంగీకరించి **`Ctrl+Space`** నొక్కి పట్టుకుని మాట్లాడండి. ఎప్పుడైనా ఆపడానికి **`Esc` రెండుసార్లు** నొక్కండి, లేదా ట్రే ఐకాన్‌పై రైట్-క్లిక్ → **Quit** చేయండి.

---

## 8. Proposed Milestone Reorder (Usable App Earlier)

Today the plan puts **M6 → M7 → M8 → M9 → M10 → M11 → M12 → M13**. Reordering gets a real, clickable desktop app to you (and friends) **much sooner** with no wasted rework:

| Order | Milestone | Why here? | Depends on M7 / M8? | Effort | Risk |
|---|---|---|---|---|---|
| 1 | **M9-mini** (GUI window, live mic PTT WS loop, model picker, hidden key box, consent button, Quit, no-args GUI build) | Gives you a **real, usable window app** immediately after M5 | **No** — standalone Win32/D2D window + tray | Medium | Low–Medium |
| 2 | **Early M13** *(sync review with upstream `v0.2.0` **first**!)*: fix `CARGO_TARGET_DIR` in `build-msi.ps1`, switch WiX to `perUser`, add portable ZIP + Windows-only draft release workflow | Lets you test a real install/uninstall and share a safe Dry-run beta | **No** | Medium | Medium (test on clean VM) |
| 3 | **M6** (Spoken replies, WinRT `SpeechSynthesizer`, off by default, instant stop on PTT/Esc) | Adds optional voice-out | **No** | Small | Low |
| 4 | **M7** *(sync review with upstream `v0.2.0` **first**!)*: Companion cursor overlay (`WDA_EXCLUDEFROMCAPTURE`, DPI v2, multi-monitor, 8 states) | Visual polish & live state feedback | — | Medium–Large | Medium |
| 5 | **M8** (Draw overlay + `draw.event` feedback TODOs, password-field exclusion, `24`/`8` limits) | Adds Guide pointing & drawing | Needs M7 overlay host | Medium | Medium |
| 6 | **M9-full** (Full 7-step onboarding + all 7 Settings tabs, answer card) | Completes Mac UI parity | Answer card / speech bubble reuse M7/M8 | Medium | Low |
| 7 | **M10** (Drive mode consent, takeover, release held keys, indigo confirmation pill + terminal-open confirm) | High-risk real-input mode (VM/Sandbox test first) | Confirmation pill benefits from M7 overlay | Medium–Large | **High** |
| 8 | **M11–M12** (History, task book, launch at login, opt-in signed updater pointing to your fork) | Convenience & maintenance | No | Medium | Low–Medium |
| 9 | **M14** (Final parity audit, `WINDOWSFALL_ACCEPTANCE.md`, final signed MSI if approved) | Honest ship check | All above | Small–Medium | Low |

**Mandatory sync checkpoints preserved:** Re-run upstream `v0.2.0+` sync review **before Early M13** and **before M7**.

---

*Waiting for your approval before writing any code for Part B (and before starting M6 or M9-mini).*
