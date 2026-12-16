# WindowsFall త్వరిత ప్రారంభ మార్గదర్శి (Windows 10 21H2+ & Windows 11)

> WindowsFall అనేది `walidboulanouar` రూపొందించిన [Freefall](https://github.com/walidboulanouar/freefall) (MIT లైసెన్స్) యొక్క **అనధికారిక** Windows రూపం. అసలు `LICENSE` అలాగే ఉంచబడింది. ఇది అధికారికమైనది లేదా అప్‌స్ట్రీమ్ ఆమోదించినది కాదు.

ఈ మార్గదర్శి ప్రోగ్రామర్లు కానివారికి కూడా సులభంగా అర్థమయ్యేలా సాధారణ మాటల్లో వ్రాయబడింది. **(ధృవీకరించబడలేదు)** అని గుర్తించినవి తప్ప మిగతా కమాండ్లన్నీ ఈ Windows 11 PCలో రన్ చేసి పరీక్షించబడ్డాయి.

---

## 1. ఈరోజు ఏమి పని చేస్తుంది — ఇంకా ఏమి లేదు

**ఈరోజు పని చేసేవి:**
- **ట్రే ఐకాన్** (`windowsfall tray`): టాస్క్‌బార్ నోటిఫికేషన్ ప్రాంతంలో నీలం రంగు ఫాలింగ్-కర్సర్ ఐకాన్ (5 స్థితులు: Idle, Listening, Thinking, Acting, Paused), రైట్-క్లిక్ మెనూ (`Stop`, `Quit`), ఒకేసారి ఒకే కాపీ రన్ అయ్యే లాక్.
- **లోకల్ బ్రెయిన్‌ను ఆటోమేటిక్‌గా స్టార్ట్ మరియు స్టాప్ చేయడం**: Windows Job Object ఉపయోగిస్తుంది, కాబట్టి `windowsfall.exe` మూసివేసినా లేదా ఆపినా Python బ్రెయిన్ కూడా పూర్తిగా ఆగిపోతుంది.
- **Demo మోడ్ డ్రై-రన్**: `windowsfall.exe --fake --text "show me a dry run"` (API కీ అవసరం లేదు, ఇంటర్నెట్ అవసరం లేదు, ఏదీ క్లిక్/టైప్ చేయదు).
- **సురక్షితమైన `open` కమాండ్**: `windowsfall.exe open "Notepad"` (Calculator, Paint, Settings, Downloads, Edge, Chrome, `https://...`, `mailto:...`). కన్ఫర్మేషన్ పాప్అప్ (M10) వచ్చే వరకు టెర్మినల్/షెల్స్ బ్లాక్ చేయబడ్డాయి.
- **API కీ స్టోరేజ్**: `windowsfall.exe keys set|status|delete NAME` (Windows Credential Manager లో సేవ్ అవుతుంది, ఫైళ్లలో ఎప్పుడూ ఉండదు).
- **సమ్మతి (Consent) గేట్ & ఆడియో కోర్**: `windowsfall.exe consent show|accept|revoke`, `windowsfall.exe audio devices`, `windowsfall.exe audio send-wav ...` (WAV ఫైల్‌ను ఫేక్ మైక్‌గా పంపడానికి).
- **గ్లోబల్ పుష్-టు-టాక్ డిటెక్షన్ & Esc రెండుసార్లు ఆపే స్విచ్**: డిఫాల్ట్ `Ctrl+Space` (సంఘర్షణ ఉంటే `Ctrl+Shift+Space`).

**ఇంకా సిద్ధం కానివి (తర్వాతి మైలురాళ్లలో వస్తాయి):**
- ట్రే యాప్‌లో లైవ్ మైక్రోఫోన్ WebSocket స్ట్రీమింగ్ (సమ్మతి + WASAPI క్యాప్చర్ సిద్ధంగా ఉన్నాయి; పూర్తి వాయిస్ లూప్ M9లో వస్తుంది, `whisper:small` డౌన్‌లోడ్ మీ అనుమతి కోసం ఆగింది).
- మాట్లాడే సమాధానాలు (M6).
- ఫ్లోటింగ్ కంపానియన్ కర్సర్ మరియు డ్రా ఓవర్‌లే (M7–M8).
- పాప్అప్ విండో, ఆన్‌బోర్డింగ్ స్క్రీన్లు మరియు Settings విండో (M9).
- Drive మోడ్ సమ్మతి మరియు కన్ఫర్మేషన్ పిల్ (M10).
- హిస్టరీ, టాస్క్ బుక్, లాగిన్ వద్ద స్టార్ట్, అప్‌డేటర్ (M11–M12).
- బండిల్ చేసిన Python తో సైన్ చేసిన MSI ఇన్‌స్టాలర్ (M13).
- ఇంకా `--version` ఫ్లాగ్ లేదు; `windowsfall.exe` ప్రస్తుతం **console** ప్రోగ్రామ్ (డబుల్-క్లిక్ చేస్తే నల్లని విండో కనిపించి మూసిపోతుంది).

---

## 2. అవసరమైనవి (ఈ PCలో ధృవీకరించిన వెర్షన్లు)

| టూల్ | ఈ PCలోని వెర్షన్ | తనిఖీ చేసే కమాండ్ |
|---|---|---|
| Git | `2.56.1.windows.2` | `git --version` |
| Rust (`rustc` / `cargo`) | `1.100.1` (`>= 1.85` అవసరం) | `rustc --version`, `cargo --version` |
| `cargo-deny` (ఐచ్ఛికం) | `0.22.3` | `cargo deny --version` |
| Visual Studio 2022 Build Tools (C++ + Windows 11 SDK) | VS 2022 `17.14.37906.3`, MSVC `14.44.35207`, SDK `10.0.26100.0` | Visual Studio Installer |
| Python | `3.12.10` (`D:\wf\.venv\Scripts\python.exe`) | `D:\wf\.venv\Scripts\python.exe --version` |

---

## 3. కొత్త క్లోన్ నుండి EXE బిల్డ్ చేయడం

Windows 260-అక్షరాల పాత్ పరిమితిని తప్పించుకోవడానికి **చిన్న ఫోల్డర్ పాత్** (`D:\wf`) మరియు **చిన్న బిల్డ్ ఫోల్డర్** (`C:\ft`) ఉపయోగించండి.

```powershell
# 1. మీ ఫోర్క్‌ను చిన్న పాత్‌లో క్లోన్ చేయండి (కొత్త ఫోల్డర్‌లో ధృవీకరించబడలేదు)
git clone https://github.com/theenikhilofficial/freefall.git D:\wf
cd D:\wf
git checkout windowsfall

# 2. బ్రెయిన్ కోసం Python వర్చువల్ ఎన్విరాన్‌మెంట్ (ఇక్కడ D:\wf\.venv ముందే ఉంది; కొత్తగా ధృవీకరించబడలేదు)
python -m venv D:\wf\.venv
D:\wf\.venv\Scripts\python.exe -m pip install -e ".[dev]"

# 3. రిలీజ్ EXE బిల్డ్ చేయండి (--locked)
$env:CARGO_TARGET_DIR = "C:\ft"
cargo build --locked --release --manifest-path D:\wf\clients\Cargo.toml -p windowsfall
```

మీకు కనిపించవలసిన ఫైళ్లు:
- `C:\ft\release\windowsfall.exe` (~1.62 MB)
- `C:\ft\release\windowsfall-fixture.exe` (~126 KB, ఆటోమేటెడ్ టెస్టుల కోసం మాత్రమే)

> **గోప్యతా గమనిక:** సాధారణ `cargo build --release` చేసిన EXEలో మీ Cargo రిజిస్ట్రీ పాత్ (`C:\Users\<your-username>\.cargo\registry\...`) పానిక్ మెసేజీలలో ఉంటుంది (ఈ PCలో 28 సార్లు కనిపించింది). ఇతరులతో షేర్ చేసే ముందు `clients\windows\packaging\build-msi.ps1` (`--remap-path-prefix` తో) వాడండి.

---

## 4. మొదటిసారి రన్ చేయడం (Demo మోడ్ — కీ లేదు, ఇంటర్నెట్ లేదు)

సులభమైన మరియు సురక్షితమైన మార్గం లాంచర్ స్క్రిప్ట్. దీనికి అడ్మినిస్ట్రేటర్ హక్కులు అవసరం లేదు మరియు సిస్టమ్ సెట్టింగ్‌లను మార్చదు.

```powershell
cd D:\wf
powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1
```

**స్క్రీన్‌పై మీకు ఏమి కనిపిస్తుంది:**
1. `Started WindowsFall`, `PID`, `Brain: Demo mode`, `Python: D:\wf\.venv\Scripts\python.exe`, `Ready: True` అని ప్రింట్ అవుతుంది.
2. టాస్క్‌బార్ **కుడివైపు కింద** చూడండి. నీలం రంగు ఫాలింగ్-కర్సర్ ఐకాన్ కనిపించకపోతే చిన్న **`^` బాణం** (దాచిన ఐకాన్లు) క్లిక్ చేయండి.
3. ఐకాన్‌పై రైట్-క్లిక్ చేస్తే స్థితి, **Stop**, **Quit** కనిపిస్తాయి.

**సురక్షితంగా ఆపడం (ఏదైనా ఒకటి):**
- రన్ చేయండి: `powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1 -Stop`
- లేదా ట్రే ఐకాన్‌పై రైట్-క్లిక్ → **Quit**
- లేదా **1 సెకనులో Esc రెండుసార్లు** నొక్కండి (ఆపై ట్రే మూసివేయడానికి రైట్-క్లిక్ → **Quit**)

**ఏమీ బ్యాక్‌గ్రౌండ్‌లో రన్ అవ్వట్లేదని తనిఖీ చేయడం:**
```powershell
Get-Process -Name windowsfall -ErrorAction SilentlyContinue
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*freefall.cli serve*" }
```
రెండు కమాండ్లూ ఏమీ చూపించకూడదు.

**ట్రే లేకుండా చిన్న డ్రై-రన్ టెస్ట్:**
```powershell
C:\ft\release\windowsfall.exe --fake --text "show me a dry run"
```
(దీనికి `ws://127.0.0.1:8765/v1/session` పై బ్రెయిన్ రన్ అవుతూ ఉండాలి; ఏదీ క్లిక్/టైప్ చేయదు.)

---

## 5. API కీను సురక్షితంగా సేవ్ చేయడం

API కీలు **ఎప్పుడూ** `settings.json`, లాగ్స్, లేదా స్క్రిప్టులలో సేవ్ కావు. అవి కేవలం **Windows Credential Manager** లో `WindowsFall/` పేరుతో ఉంటాయి.

```powershell
# కీ సేవ్ చేయండి (టైప్ చేసేటప్పుడు అక్షరాలు కనిపించవు)
C:\ft\release\windowsfall.exe keys set OPENAI_API_KEY

# కీలు ఉన్నాయా లేదా చూడండి ("present" లేదా "absent" మాత్రమే చూపిస్తుంది)
C:\ft\release\windowsfall.exe keys status

# కీ తొలగించండి
C:\ft\release\windowsfall.exe keys delete OPENAI_API_KEY
```

*(కీని ఎప్పుడూ కమాండ్ లైన్‌లో నేరుగా ఇవ్వకండి — `windowsfall keys` దాన్ని తిరస్కరిస్తుంది.)*

---

## 6. భద్రతా సూచనలు

- ఎప్పుడూ ముందుగా **dry-run** మరియు **Demo** తో ప్రయత్నించండి.
- టెస్టుల సమయంలో ప్రైవేట్ యాప్స్, పాస్‌వర్డ్‌లు, బ్యాంకింగ్ పేజీలు, ఈమెయిల్ డ్రాఫ్ట్‌లు మూసి ఉంచండి.
- **1 సెకనులో Esc రెండుసార్లు** అన్నీ ఆపేస్తుంది (గమనిక: Administrator/UAC విండో ఫోకస్‌లో ఉన్నప్పుడు Windows సాధారణ హుక్స్‌ను బ్లాక్ చేస్తుంది — వేరే విండో క్లిక్ చేసి నొక్కండి లేదా `-Stop` వాడండి).
- ప్రమాదకరమైన టెస్టులను (Drive మోడ్, స్ట్రెస్ టెస్టులు) మీ ప్రధాన ఖాతా లేదా అసలు ఫైళ్లపై రన్ చేయకండి.

---

## 7. Windows SmartScreen మరియు యాంటీవైరస్

ఈ లోకల్ బిల్డ్ **సైన్ చేయబడలేదు (unsigned)**, కాబట్టి కాపీ లేదా డౌన్‌లోడ్ చేసినప్పుడు Windows హెచ్చరించవచ్చు.

- రన్ చేసే ముందు SHA-256 ఫింగర్‌ప్రింట్ తనిఖీ చేయండి:
  ```powershell
  Get-FileHash C:\ft\release\windowsfall.exe -Algorithm SHA256
  ```
- **Microsoft Defender ని ఎప్పుడూ ఆఫ్ చేయకండి.**
- ఈ రిపో నుండి మీరే బిల్డ్ చేసి, దాని అర్థం పూర్తిగా తెలిస్తే తప్ప యాంటీవైరస్ exclusions లో యాడ్ చేయకండి.

---

## 8. ఈరోజు అన్‌ఇన్‌స్టాల్ మరియు క్లీన్-అప్

ఇంకా MSI లేదు కాబట్టి తొలగించడం సులభం:

```powershell
# 1. రన్ అవుతుంటే ఆపండి
powershell -ExecutionPolicy Bypass -File D:\wf\scripts\run-windowsfall.ps1 -Stop

# 2. సేవ్ చేసిన API కీలను తొలగించండి (ఐచ్ఛికం)
C:\ft\release\windowsfall.exe keys delete OPENAI_API_KEY

# 3. లోకల్ డేటా (లాగ్స్, సెట్టింగ్స్) తొలగించండి
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\WindowsFall" -ErrorAction SilentlyContinue

# 4. బిల్డ్ అవుట్‌పుట్ తొలగించండి
Remove-Item -Recurse -Force "C:\ft" -ErrorAction SilentlyContinue

# Run కీ తనిఖీ (ఈరోజు WindowsFall ఇందులో ఏదీ వ్రాయదు; ఈ PCలో 0 ఎంట్రీలు ధృవీకరించబడ్డాయి)
Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue
```

---

## 9. సమస్యల పరిష్కారం

| సమస్య | సాధారణ కారణం | పరిష్కారం |
|---|---|---|
| **ట్రే ఐకాన్ కనిపించడం లేదు** | Windows 11 దాన్ని దాచిన ఐకాన్లలో ఉంచింది | టాస్క్‌బార్ గడియారం పక్కన చిన్న **`^` బాణం** క్లిక్ చేయండి. |
| **బ్రెయిన్ కనుగొనబడలేదు** | `.venv` లేని ఫోల్డర్ (ఉదా: `C:\`) నుండి EXE స్టార్ట్ చేశారు | `scripts\run-windowsfall.ps1` వాడండి లేదా షార్ట్‌కట్ **Start in** ఫోల్డర్‌ను `D:\wf` గా పెట్టండి. |
| **పోర్ట్ ఇప్పటికే ఉపయోగంలో ఉంది** | వేరే ప్రోగ్రామ్ ఆ పోర్ట్ వాడుతోంది | `-Port` ఇవ్వకుండా `run-windowsfall.ps1` రన్ చేయండి; అది ఖాళీ పోర్ట్ తీసుకుంటుంది. WindowsFall వేరే ప్రోగ్రామ్‌ను ఎప్పుడూ ఆపదు. |
| **Access denied** (ఉదా: మైక్రోఫోన్) | Windows మైక్రోఫోన్ ప్రైవసీ ఆఫ్‌లో ఉంది | **Settings → Privacy & security → Microphone** (`ms-settings:privacy-microphone`) ఆన్ చేయండి. |
| **Esc నొక్కినా ఏమీ జరగడం లేదు** | Administrator/UAC విండో ఫోకస్‌లో ఉంది లేదా ఒక్కసారే నొక్కారు | **1 సెకనులో Esc రెండుసార్లు** నొక్కండి. Admin విండో అయితే ముందుగా వేరే విండో క్లిక్ చేయండి లేదా `run-windowsfall.ps1 -Stop` వాడండి. |
| **యాంటీవైరస్ బ్లాక్ చేసింది** | కీబోర్డ్ హుక్స్ / `SendInput` ఉన్న unsigned యాప్ | Defender ఆఫ్ చేయకండి. SHA-256 హ్యాష్ మీ బిల్డ్‌తో సరిపోతుందో చూడండి. |
