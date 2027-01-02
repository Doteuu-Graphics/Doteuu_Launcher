# 도트 런처 (Dot Launcher)

플레이어를 위한 마인크래프트 **서버 전용 런처**예요.
서버 관리자가 알려 준 주소를 한 줄 넣으면, 그 서버에 필요한 **모드·설정·리소스팩을 자동으로 맞추고** 게임을 켜서 **바로 접속**시켜 줘요.

> 현재 상태: **1.4.4 공개** (2027-01-02, Windows). 바뀐 것은 [변경 기록](CHANGELOG.md)에 있어요.
>
> 서버 목록·공지·Microsoft 로그인, 게임 파일 받기, 모드 로더(Fabric·NeoForge·Forge) 설치, 서버의 모드·설정 맞추기, 실행 후 바로 접속까지 동작해요. Bedrock은 Windows에서 공식 게임을 열어 주는 데까지예요.

## 이런 걸 할 수 있어요
- **서버 목록**: 서버 이름·아이콘·배경 슬라이드(GIF·움직이는 WebP도 재생, 게임 중·최소화·움직임 줄이기 때는 멈춤)·실시간 상태(접속 인원·지연, 점검 중이면 남은 시간과 안내), 그리고 *Java Only / Bedrock Only / Java & Bedrock* 배지.
- **자동 준비**: Mojang 공식 서버에서 게임·라이브러리·자바 런타임을 받고, 서버가 정한 모드·설정을 받아 **크기와 해시를 모두 확인**한 뒤 넣어요. 내가 직접 넣은 모드는 지우지 않고 보관 폴더(`.dot/kept`)로 옮겨요. 서버가 모드를 바꾸면 바뀌기 전 파일은 최근 3번 업데이트분만 `.dot/replaced`에 남습니다.
- **모드 로더**: 서버가 Fabric·NeoForge·Forge를 쓰면 그 로더도 알아서 설치해요. NeoForge·Forge는 각 로더의 공식 설치 파일을 공식 배포처에서 받아 해시를 확인한 뒤 처음 한 번만 실행해요(Forge는 마인크래프트 1.17 이상). NeoForge·Forge는 후원과 내려받기 페이지 광고로 운영돼요. 도움이 되었다면 [NeoForged](https://neoforged.net/)·[Forge](https://files.minecraftforge.net/)를 응원해 주세요.
- **게임 메모리 자동**: 서버가 정한 권장 메모리를 내 PC가 감당하는 만큼까지 저절로 줘요. 부족하면 플레이를 누를 때 먼저 알려 주고, 설정에서 직접 정할 수도 있어요.
- **공지**: 오른쪽에 최신 공지가 썸네일 카드로 보이고, 누르면 펼쳐서 읽어요. 켜 둔 동안 새 공지를 알아서 다시 읽어요.
- **선택 설치**: 서버가 허락한 묶음(예: 쉐이더)을 켜고 끌 수 있어요.
- **스킨**: 로그인하면 오른쪽 위 계정 버튼에 내 스킨 얼굴이 보여요. **스킨** 탭에서 스킨을 3D로 돌려 보고, PNG 파일을 골라(또는 끌어다 놓아) 미리 본 뒤 계정에 적용하거나, 팔 모양(클래식·슬림)을 바꾸거나, 이미지 편집기로 열어 고친 뒤 다시 불러올 수 있어요. 계정 스킨은 **계정에 적용**을 눌러야 바뀌어요.
- **Bedrock(Windows)**: Bedrock 서버나 *Java & Bedrock* 서버에서 플레이(또는 "Bedrock으로 플레이")를 누르면, Microsoft Store에서 설치한 공식 Minecraft for Windows의 **서버 탭에 그 서버를 넣고** 게임을 열어요. 게임에서 서버 탭 → 그 서버를 누르면 접속돼요. 게임이 이미 켜져 있으면 목록에 넣지 않고 주소만 복사해 둬요(서버 추가에 붙여 넣기). 게임 판이 서버와 다르면 미리 알려 줘요. 런처는 게임 파일을 받거나 바꾸지 않아요. 게임이 없으면 Microsoft Store 페이지를 열어요. macOS·Linux에서는 접속 방법과 주소 복사만 보여 줘요.
- **안전**: 로그인 정보는 Windows 자격 증명 관리자에만 저장하고, 받는 파일은 모두 서버 관리자가 명세에 적은 크기·해시와 맞는지 확인해요.

---

## 1. 플레이어: 설치하고 플레이하기 (Step by Step)

1. [Releases](https://github.com/Doteuu-Graphics/Doteuu_Launcher/releases)에서 받아요.
   - `DotLauncher_<버전>_x64-setup.exe` — 설치형(관리자 권한 필요 없음, 바탕 화면·시작 메뉴 바로 가기)
   - `DotLauncher_<버전>_x64_portable.zip` — 압축을 풀고 `DotLauncher.exe` 실행(데이터는 그 폴더의 `data\`)
2. "Windows의 PC 보호" 창이 뜨면 **추가 정보 → 실행**(코드 서명 준비 중이라 그래요). 다른 프로그램을 더 설치할 필요는 없어요.
3. 처음 화면에 **서버 관리자에게 받은 주소**를 붙여 넣고 **불러오기**.
   예: `https://example.github.io/our-server/distribution.json`
4. 오른쪽 위 **로그인 → Microsoft로 로그인**. 브라우저에서 로그인하면 자동으로 이어져요. (Minecraft: Java Edition을 가진 계정이어야 해요.)
5. 홈에서 **플레이**. 처음에는 게임 파일(약 1GB)을 받느라 시간이 걸립니다. 다른 서버로 바꾸려면 플레이 옆 **서버 선택**을 누르세요.
   - 준비가 끝나면 "게임을 켜는 중"이 나옵니다. 모드가 많은 서버는 게임 창이 뜰 때까지 1분쯤 걸릴 수 있습니다.
   - 게임 창이 뜨면 런처는 최소화되고, 게임을 끄면 다시 나타납니다. 런처를 계속 보고 싶으면 설정에서 **게임 중 런처 숨기기**를 끄세요.
6. 플레이 버튼 아래 막대에서 진행 상황(확인 → 받기 → 모드·설정 맞추기 → 로그인)을 볼 수 있어요. **취소**로 멈출 수 있어요.

> 런처를 지워도 게임 파일·설정은 남아요: 설치형은 `%APPDATA%\Doteuu\Dot Launcher\data`, 포터블은 폴더 안 `data\`.

---

### 런처 업데이트

화면 오른쪽 위 설정 아이콘 옆에 **지금 버전**(예: `v1.4.4`)이 보입니다.

- **런처를 켤 때** 새 버전이 있는지 바로 확인합니다. 새 버전이 있으면 안내 창이 열립니다. **받고 설치**를 누르거나 **나중에**로 닫을 수 있습니다.
- **플레이를 누를 때**도 먼저 확인합니다. 새 버전이 있으면 게임을 켜기 전에 업데이트를 안내합니다. 꼭 지금 해야 한다면 **이번에는 그대로 플레이**를 고를 수 있고, 그러면 런처를 끌 때까지 같은 버전은 다시 묻지 않습니다.
- 인터넷이나 GitHub에 문제가 있어 확인하지 못하면(8초까지 기다립니다) 그대로 게임을 켭니다.
- **버전을 누르면** 업데이트 창이 열립니다. **지금 확인**으로 바로 확인하고, 새 버전이 있으면 변경 내용을 읽은 뒤 **받고 설치**를 누르면 됩니다. 새 버전이 있을 때는 버전 표시 둘레가 강조되고 점이 깜빡입니다.
  1. 새 버전 파일을 받습니다(진행률 표시).
  2. 받은 파일이 릴리스에 적힌 SHA-256과 같은지 확인합니다. 다르면 설치하지 않습니다.
  3. 런처가 꺼지고, 설치형은 설치 파일이 조용히 설치되고, 포터블은 같은 폴더에 새 파일을 덮어씁니다(`data\` 폴더는 그대로). 게임이 켜져 있으면 끈 뒤에 업데이트합니다.
  4. 새 버전으로 다시 켜집니다.
- **자동으로 확인**: 켤 때, 플레이할 때, 켜 둔 동안 12시간마다 확인합니다. 업데이트 창에서 끌 수 있고, 끄면 위의 안내도 나오지 않습니다. **시험판(pre-release)도 받기**도 여기서 고릅니다.
- 개발용 빌드와 macOS·Linux에서는 **릴리스 페이지 열기**로 직접 받습니다.

## 2. 서버 관리자: 내 서버에 쓰기

대부분은 **런처를 고칠 필요가 없어요.** 아래에서 맞는 방법을 고르세요.

| 방법 | 빌드 | 플레이어가 할 일 | 이럴 때 |
| --- | --- | --- | --- |
| **A. 주소만 알려 주기** (추천) | 필요 없음 | 공식 런처에 주소 한 줄 붙여 넣기 | 거의 모든 경우 |
| **B. 주소가 들어간 런처 묶어 주기** | 필요 없음 | 받은 zip을 풀어 실행만 | 주소 넣는 것도 귀찮게 하고 싶지 않을 때 |
| **C. 내 이름·로고로 바꾼 런처 만들기** | 필요함 | 내 런처를 받아 실행 | 우리 서버 전용 런처를 따로 배포하고 싶을 때 |

### A. 주소만 알려 주기
1. [도트 퍼블리셔](https://github.com/Doteuu-Graphics/Doteuu_Publisher)로 서버를 만들고 **게시**하면 `https://…/distribution.json` 주소가 나와요.
2. 플레이어에게 공식 도트 런처와 이 주소를 알려 주세요. 끝!
3. 강조색은 빌드 없이 바꿀 수 있어요: `distribution.json`의 `branding.accentColor` (예: `"#3A6EA5"`). 배경과 대비가 충분할 때만 쓰여요.

### B. 주소가 들어간 런처 묶어 주기 (`launcher.json`)
1. 공식 **포터블 zip**을 받아 압축을 풀어요.
2. 같은 폴더(`DotLauncher.exe` 옆)에 메모장으로 `launcher.json` 파일을 만들고 이렇게 적어요.
   ```json
   { "distribution": "https://example.github.io/our-server/distribution.json" }
   ```
3. 폴더를 다시 zip으로 묶어 플레이어에게 나눠 줘요. 이 런처는 처음부터 그 서버 목록을 보여 주고, 플레이어가 주소를 바꿀 수 없어요.

> 서버 목록 주소와 그 안의 접속 주소는 런처를 가진 사람이면 누구나 볼 수 있어요(비밀이 아니에요). 접속 주소에는 집 IP 대신 도메인을 쓰세요.

### C. 내 이름·로고로 바꾼 런처 만들기 (Step by Step)

코딩을 몰라도 **GitHub 웹 화면만으로** 할 수 있게 정리했어요. 고칠 파일은 몇 개뿐이고, 빌드는 GitHub가 대신 해 줘요.

#### C-0. 먼저 알아 둘 것
- **Microsoft 로그인 승인이 가장 큰 관문이에요.** 내 런처로 마인크래프트에 로그인하려면, 내가 등록한 Microsoft 앱 ID가 Mojang의 승인을 받아야 해요(며칠~몇 주). 승인 전에는 로그인이 안 돼요 → [MICROSOFT_LOGIN_SETUP.md](docs/guides/MICROSOFT_LOGIN_SETUP.md). 승인을 기다리기 어렵다면 A·B 방법을 쓰세요.
- **라이선스를 지켜야 해요**(맨 아래 체크리스트). 특히 다른 이름을 쓰고, `Powered by Dot. Launcher & Dot. Core` 문구는 남겨야 해요.

#### C-1. 내 GitHub에 복사하기 (Fork)
1. <https://github.com> 계정으로 로그인해요.
2. 이 저장소 오른쪽 위 **Fork → Create fork**. 이제 `https://github.com/<내 계정>/Doteuu_Launcher`가 생겨요.
3. 내 저장소의 **Actions** 탭 → **I understand my workflows, go ahead and enable them**을 눌러 자동 빌드를 켜요.

#### C-2. 이름·색 바꾸기 — `crates/dl-core/src/brand.rs`
내 저장소에서 파일을 열고 오른쪽 위 ✏️(Edit)를 눌러 고친 뒤 **Commit changes**. 따옴표 `"` 안의 글자만 바꾸면 돼요.

| 줄 | 뜻 | 예시 |
| --- | --- | --- |
| `NAME` | 창 제목·정보 화면 이름(영문) | `"Our Server Launcher"` |
| `NAME_KO` | 한국어 이름 | `"우리 서버 런처"` |
| `DATA_ORG`, `DATA_NAME` | 데이터 폴더·로그인 저장 이름. 공식 런처와 섞이지 않게 **꼭 바꾸세요** (배포한 뒤 바꾸면 플레이어가 다시 로그인해야 해요) | `"OurServer"`, `"Our Launcher"` |
| `USER_AGENT` | 다운로드할 때 알리는 이름(영문·숫자·`-`) | `concat!("OurLauncher/", env!("CARGO_PKG_VERSION"))` |
| `ACCENT_LIGHT`, `ACCENT_DARK` | 강조색 (빨강, 초록, 파랑 — 0~255). 밝은 테마용·어두운 테마용 | `(58, 110, 165)`, `(120, 170, 220)` |
| `ATTRIBUTION` | ⚠️ **바꾸거나 지우면 안 돼요** (라이선스 조건) | 그대로 |

#### C-3. 왼쪽 위 로고 — `crates/dl-core/assets/wordmark.svg`
- 가로로 긴 SVG 그림 한 장이에요. Inkscape·Figma·Illustrator 등에서 만든 SVG로 통째로 바꾸세요.
- **글자는 `fill="currentColor"`** 로 두면 밝은·어두운 테마에 맞게 글자색이 바뀌어요.
- 강조색으로 칠하고 싶은 부분은 `fill="#ACCENT"`로 두면 C-2의 강조색으로 바뀌어요.
- 맨 위 `<svg … viewBox="…">`의 가로·세로 비율대로 크기가 정해져요(높이 26픽셀 기준).
- 글꼴에 의존하지 않도록 글자는 **윤곽선(패스)으로 변환**해 두세요.

#### C-4. 실행 파일·설치 파일 아이콘 — `crates/dl-app/assets/dot-launcher.ico`
- 256×256 정사각형 PNG를 만들고, 이미지 편집기나 변환 도구로 `.ico`(16·32·48·256 크기 포함)로 저장해 같은 이름으로 바꿔 넣어요.
- 같은 폴더 `dot-launcher.rc`의 `CompanyName`·`FileDescription`·`ProductName`도 내 이름으로 바꿔요(파일 속성에 보이는 정보).

#### C-5. 설치 파일 이름 — `packaging/windows/installer.nsi`
위쪽 몇 줄만 바꿔요.
```nsis
!define APP_NAME "Our Server Launcher"      ; 설치 폴더 이름(영문)
!define APP_NAME_KO "우리 서버 런처"          ; 바로 가기·설치 화면 이름
!define APP_PUBLISHER "OurServer"           ; 게시자
!define APP_KEY "OurServerLauncher"         ; 제거 목록 키(영문, 공백 없이)
```
같은 파일의 `URLInfoAbout` 줄도 내 저장소 주소로 바꿔요.

#### C-6. 비밀값·설정 넣기 (GitHub 설정 화면)
내 저장소 **Settings → Secrets and variables → Actions**.

| 탭 | 이름 | 값 |
| --- | --- | --- |
| **Secrets** → New repository secret | `DL_MS_CLIENT_ID` | C-0에서 등록·승인받은 Microsoft 앱(클라이언트) ID |
| **Variables** → New repository variable | `DL_DISTRIBUTION_URL` | (선택) 이 런처가 늘 보여 줄 서버 목록 주소. 넣으면 플레이어가 바꿀 수 없어요 |

> 이 값들은 소스 파일에 직접 적지 마세요. 공개 저장소에 남아요.

#### C-7. 빌드해서 받기
1. 내 저장소 **Actions → release → Run workflow → Run workflow**.
2. 10~15분 뒤 초록색 ✅가 되면 그 실행을 눌러 아래쪽 **Artifacts**에서 `DotLauncher-windows`를 받아요. 안에 설치 파일과 포터블 zip이 있어요.
3. 정식으로 나눠 줄 때는 `Cargo.toml`의 `version`을 올려 커밋한 뒤, **Releases → Draft a new release**에서 **Choose a tag**에 `v`+버전(예: `v1.0.1`)을 새로 만들어 **Publish release**를 눌러요. 10~15분 뒤 GitHub가 빌드한 설치 파일과 포터블 zip이 그 릴리스에 붙어요(태그와 버전이 다르면 빌드가 멈춰요).
4. 내 런처는 코드 서명이 없어서 Windows 경고가 떠요. 서명은 각자 준비해야 해요(공식 런처의 서명은 포크에 쓰이지 않아요).

#### C-8. 원본이 업데이트되면
내 저장소 첫 화면의 **Sync fork → Update branch**로 원본의 새 기능을 가져와요. 내가 고친 줄과 겹치면 GitHub가 알려 줘요.

#### C-9. (선택) 내 PC에서 빌드하기
GitHub Actions 대신 내 PC에서 빌드하고 싶을 때만.

1. 설치: [Git](https://git-scm.com) · [Rust](https://rustup.rs) · [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)("C++를 사용한 데스크톱 개발" 선택) · 설치 파일까지 만들려면 [NSIS](https://nsis.sourceforge.io)
2. 받기:
   ```powershell
   git clone https://github.com/<내 계정>/Doteuu_Launcher.git
   cd Doteuu_Launcher
   ```
3. `.env.example`을 `.env`로 복사해 `DL_MS_CLIENT_ID=`(필수)와 `DL_DISTRIBUTION_URL=`(선택)을 채워요. `.env`는 커밋되지 않아요.
4. 빌드와 포장:
   ```powershell
   cargo build --release -p dl-app
   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
   ```
5. 결과는 `target/release/bundle/`(설치 파일·포터블 zip). Visual C++ 런타임이 exe 안에 들어가서 다른 PC에서도 바로 실행돼요.

#### C-10. 라이선스 체크리스트 (꼭 확인)
- [ ] 프로그램 이름을 바꿨고, 도트 런처의 **수정판**이라고 README 등에 밝혔다.
- [ ] 정보 화면과 README에 **`Powered by Dot. Launcher & Dot. Core`** 가 그대로 있다.
- [ ] 받은 사람이 내가 고친 **소스 코드**를 얻을 수 있다(포크 저장소를 공개로 두면 돼요).
- [ ] "dot.", "Doteuu" 이름·로고를 내 런처의 이름이나 로고로 쓰지 않았다.
- [ ] Minecraft 공식 제품이 아니라는 안내를 지우지 않았다.

자세한 조건: [LICENSE](LICENSE) · [NOTICE](NOTICE) · [docs/guides/CUSTOMIZE.md](docs/guides/CUSTOMIZE.md)

#### C-11. 내 런처가 스스로 업데이트하게 하기 (비공개 저장소 포함)

프로그램은 **빌드할 때 정한 GitHub 저장소의 릴리스**에서 새 버전을 찾아요. 포크해서 내 이름으로 배포해도, 저장소를 비공개로 두어도 그 저장소의 새 릴리스를 감지하고 받아 설치할 수 있어요.

| 빌드 값 | 뜻 |
| --- | --- |
| `DL_UPDATE_REPO` | 업데이트를 볼 저장소 `owner/name`. 비우면 `Cargo.toml`의 `repository`(공식 빌드는 `Doteuu-Graphics/Doteuu_Launcher`) |
| `DL_UPDATE_TOKEN` | **비공개 저장소일 때만.** 그 저장소를 읽을 수 있는 토큰 |

**Step by Step — 포크한 저장소에서 자동 업데이트 받기**
1. 저장소를 포크하고 **Actions**를 켜요. 릴리스 워크플로(`.github/workflows/release.yml`)는 `DL_UPDATE_REPO`에 `github.repository`(바로 그 포크)를 넣어 빌드해요. 따로 설정할 것이 없어요.
2. 버전을 올릴 때는 `Cargo.toml`의 `version`을 올려 커밋하고, `v`+버전 태그(예: `v1.0.1`)로 릴리스를 만들어요. 워크플로가 설치 파일(`*_x64-setup.exe`)·포터블 zip(`*_x64_portable.zip`)·`SHA256SUMS.txt`를 그 릴리스에 올려요.
3. 초안(draft) 릴리스를 **Publish**하면, 이미 설치된 프로그램들이 자동 확인 때 그 버전을 찾아요. 초안·태그가 버전 모양이 아닌 릴리스는 무시해요.

**저장소가 비공개라면** GitHub API가 토큰 없이는 릴리스를 보여 주지 않아요. 둘 중 하나를 골라요.
- **A. 빌드에 읽기 토큰 넣기** — GitHub → Settings → Developer settings → **Fine-grained tokens** → Generate new token
  1. Repository access: **Only select repositories** → 그 저장소 하나
  2. Permissions → Repository permissions → **Contents: Read-only** (다른 권한은 주지 않아요)
  3. 만든 토큰을 저장소 **Settings → Secrets and variables → Actions → New repository secret**에 이름 `DL_UPDATE_TOKEN`으로 넣어요. 내 PC 빌드는 `.env`에 `DL_UPDATE_TOKEN=`으로.
  - ⚠️ 이 토큰은 프로그램 안에 들어가요. **프로그램을 가진 사람은 누구나 꺼낼 수 있고, 그 저장소의 소스와 릴리스를 읽을 수 있어요.** 믿는 사람에게만 나눠 줄 때 쓰고, 만료일을 정해 두고, 새는 것 같으면 바로 폐기하세요.
- **B. 사용자가 직접 토큰 넣기** — 업데이트 창 → **업데이트 설정 → 비공개 저장소 토큰**에 넣어요. OS 보호 저장소(Windows 자격 증명 관리자 등)에만 저장되고 화면에 다시 보이지 않아요. 저장소에 초대받은 사람만 쓸 수 있어요.
- (대안) 소스는 비공개로 두고 **릴리스만 올리는 공개 저장소**를 따로 만들어 `DL_UPDATE_REPO`를 그쪽으로 정하면 토큰이 필요 없어요.

받은 파일은 GitHub가 기록한 SHA-256(`digest`) 또는 `SHA256SUMS.txt`와 맞아야 설치돼요. 둘 다 없으면 설치하지 않아요. 확인·설치 규칙은 세 제품이 함께 쓰는 Core 크레이트 [`dot-update`](https://github.com/Doteuu-Graphics/Doteuu_Core/tree/main/crates/dot-update)에 있어요.
- 비공개 저장소로 런처를 나눠 줄 때도 위 C-10 체크리스트의 "받은 사람이 소스를 얻을 수 있다"는 지켜야 해요(요청하면 소스를 줄 수 있게).

---

## 3. 도트 제품군은 어떻게 함께 동작하나요?

```mermaid
flowchart LR
  P["도트 퍼블리셔<br/>모드·설정·공지 정하기"] -->|"게시 (GitHub)"| D[("distribution.json<br/>+ 플레이어용 명세 · 공지")]
  D -->|"서버 목록 주소"| L["도트 런처<br/>(여기)"]
  D -->|"배포 연결"| E["도트 서버 엔진<br/>서버에 플러그인·설정 적용"]
  L -->|"게임 실행 + 바로 접속"| S(("마인크래프트 서버"))
  E -->|"서버 구동"| S
```

1. 서버 관리자가 **도트 퍼블리셔**에서 서버마다 모드·설정·공지를 정하고 게시해요.
2. **도트 서버 엔진**은 같은 배포에서 서버용 플러그인·설정을 받아 서버를 맞춰요.
3. **도트 런처**는 서버 목록과 플레이어용 모드·설정을 받아 플레이어 PC를 서버와 똑같이 맞추고, 그 서버로 바로 접속시켜요.
4. 서버를 바꾸면(모드 추가 등) 관리자는 다시 게시만 하면 되고, 플레이어는 다음 플레이 때 자동으로 맞춰져요.
5. 파일 형식은 [Doteuu Core](https://github.com/Doteuu-Graphics/Doteuu_Core)에 공개돼 있어요. 퍼블리셔 없이 직접 만든 `distribution.json`도 읽어요.

---

## 개발자용

| 경로 | 내용 |
| --- | --- |
| `crates/dl-core` | UI와 무관한 로직(서버 목록·로그인·게임 파일·동기화·공지), 테스트 |
| `crates/dl-app` | 데스크톱 앱 (UI: [Freya](https://freyaui.dev), Skia로 직접 그림, 웹뷰 없음) |

- 테스트·개발 실행: `cargo test -p dl-core` · `cargo run -p dl-app` · 개발용 서버 목록으로 실행 `pwsh -File dev/run-dev.ps1 -Build`
- 시험 중에는 `DL_DATA_DIR`로 임시 데이터 폴더를 지정해 실제 데이터를 건드리지 마세요.
- **서버 목록을 찾는 순서**: ① 환경 변수 `DL_DISTRIBUTION`(개발용) ② exe 옆 `launcher.json` ③ 빌드 때 넣은 `DL_DISTRIBUTION_URL` ④ 플레이어가 설정에 넣은 주소. 마지막으로 받은 목록은 저장해 두고 오프라인일 때 보여 줘요.
- **게임 파일**: Mojang 공식 주소에서만 받고 SHA-1로 모두 검사해요. 공용 파일은 `game/`, 서버별 게임 폴더는 `instances/<서버 id>/`.
- **서버의 모드·설정**: `client-manifest.json`(Core 명세 v1)대로 받아 크기와 `sha256`/`sha512`를 확인해요. `enforce`는 늘 맞추고 `initial`은 없을 때만 놓아요. 빠진 파일은 지우지 않고 `.dot/removed/<시각>/`로 옮기고, `saves`·`screenshots`·`servers.dat` 등은 건드리지 않아요.
- 릴리스: `v*` 태그 → GitHub Actions(`.github/workflows/release.yml`)가 설치 파일·포터블 zip을 만들어 초안 릴리스에 올려요.

## Code signing policy

Windows 릴리스는 아직 코드 서명이 없어요(SignPath Foundation 무료 서명은 받지 못해 다른 방법을 고르는 중). 릴리스마다 `SHA256SUMS.txt`로 파일을 확인할 수 있어요. 서명 정책·연결하는 곳·개인정보 처리: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)

## 라이선스

[GNU GPL v3.0 only](LICENSE)에 **7조 추가 조항**([NOTICE](NOTICE))을 더해 배포해요.

- 이 코드를 고치거나 바탕으로 만든 프로그램을 배포하면 그 프로그램도 GPL-3.0으로 소스를 공개해야 해요.
- **"Powered by Dot. Launcher & Dot. Core"** 문구를 프로그램의 정보(About) 화면과 README에 그대로 남겨야 해요 (7조 b).
- 수정판은 다른 이름을 쓰고 Dot Launcher의 수정판임을 밝혀야 하며, 공식 Doteuu 배포처럼 보이게 하면 안 돼요 (7조 c).
- "dot.", "Dot Launcher", "Dot. Core", "Doteuu" 이름과 로고의 사용권은 주지 않아요 (7조 e).
- 공식 빌드의 Microsoft 앱 ID는 소스에 없어요. 직접 빌드해 배포하려면 자기 앱을 등록·승인받아야 해요.

Powered by Dot. Launcher & Dot. Core

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
