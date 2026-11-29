# Dot Launcher

**dot.** 생태계의 플레이어용 마인크래프트 **서버 런처** — 서버 관리자가 정해 둔 서버 목록에서 골라, 그 서버가 정한 모드·설정을 자동으로 맞추고 접속한다. Java 서버와 Bedrock 서버를 한 화면에서 다룬다.

- 상태: 개발 초기 — 서버 목록·공지·Microsoft 로그인, Java 게임 준비(Mojang 공식 파일·자바 런타임)와 실행(선택한 서버로 바로 접속). Minecraft 로그인 승인 대기 중이라 실제 실행은 승인 뒤 확인한다. 서버가 정한 모드·설정 동기화와 Fabric 설치(L3)까지 된다. Bedrock(L4)은 아직 없다.
- 플랫폼 목표: Windows x64 · macOS (Intel, Apple Silicon) · Linux x86_64
- 기술: Rust, UI는 [Freya](https://freyaui.dev) (Skia로 직접 그림, 웹뷰 없음)
- 생태계 원칙과 연동 계약: Doteuu Core의 `docs/ECOSYSTEM.md`, 배포 명세 `docs/specs/MANIFEST_V1.md` (Core 저장소는 공개 준비 중)
- Microsoft 로그인 준비(앱 등록·승인 신청)와 로그인 설계: [docs/guides/MICROSOFT_LOGIN_SETUP.md](docs/guides/MICROSOFT_LOGIN_SETUP.md)

## 구조

| 경로 | 내용 |
| --- | --- |
| `crates/dl-core` | 설정·데이터 폴더 등 UI와 무관한 로직 (테스트 가능) |
| `crates/dl-app` | 데스크톱 앱 (Freya UI) — 실행 파일 `dot-launcher` |
| `spikes/` | UI 스택 비교용 임시 시제품 (곧 삭제) |

## 서버 목록 지정

**고치지 않고 그대로 써도 돼요.** 공식 런처의 설정(또는 처음 화면)에 서버 관리자에게 받은 `distribution.json`(Core 배포 명세 v1) 주소를 한 줄 넣으면 그 서버들이 보여요. 내 서버용으로 이름·색을 바꿔 빌드하는 방법은 [docs/guides/CUSTOMIZE.md](docs/guides/CUSTOMIZE.md). 찾는 순서:

1. 환경 변수 `DL_DISTRIBUTION` — 개발·시험용 (https 주소 또는 로컬 파일, 예: `dev/distribution.json`)
2. 실행 파일 옆 `launcher.json` — `{ "distribution": "https://example.com/distribution.json" }` (관리자가 함께 배포)
3. 빌드할 때 넣은 `DL_DISTRIBUTION_URL` (`.env`, 관리자의 자체 빌드)
4. 플레이어가 설정에 넣은 주소 — 위 셋이 모두 없을 때만 (있으면 설정에서 바꿀 수 없게 보인다)

마지막으로 받은 목록은 데이터 폴더에 저장해 두고, 인터넷이 안 되면 그 목록을 보여 준다.

## 개발용으로 실행해 보기 (Windows)

```powershell
pwsh -File dev/run-dev.ps1 -Build
```

개발용 서버 목록(`dev/distribution.json`), 시험용 공지(`dev/notices/`), 상태 응답 시험 서버(`dev/fake_status.py`, Python 필요)로 실행한다. 런처 데이터는 임시 폴더에만 쓴다.

## 게임 파일 (Java)

- 서버의 `client-manifest.json`에 적힌 Minecraft 버전을 Mojang 공식 주소에서만 받고, Mojang이 알려 주는 SHA-1로 모두 검사한다: 버전 정보, 클라이언트, 라이브러리(이 OS에 맞는 것), 에셋, 로그 설정, 그 버전이 요구하는 **Mojang 자바 런타임**.
- 받은 파일은 데이터 폴더의 `game/`에 두고 서버끼리 함께 쓴다. 서버마다 게임 폴더는 `instances/<서버 id>/`(세이브·옵션·로그)이다.
- 실행할 때 선택한 서버 주소로 바로 접속한다(`--quickPlayMultiplayer`). 로그인과 정품 확인 없이는 실행하지 않는다.

## 서버의 모드·설정 (L3)

- 서버 채널의 `client-manifest.json`(Core 명세 v1)을 따른다. 경로 규칙을 모두 검사하고, 파일은 적힌 받을 곳에서 순서대로 받아 크기와 `sha256`/`sha512`를 확인한다(해시로 캐시).
- `enforce` 파일은 늘 같게 맞추고, `initial` 파일(예: `options.txt`)은 없을 때만 놓는다. 선택 묶음은 기본값을 따른다.
- 명세에서 빠진 파일과 `managedDirectories`(보통 `mods`)의 다른 파일은 **지우지 않고** 게임 폴더의 `.dot/removed/<시각>/`로 옮긴다. `saves`·`screenshots`·`logs`·`crash-reports`·`servers.dat`와 명세의 보호 경로는 건드리지 않는다.
- `loader: fabric`이면 Fabric 공식 메타·메이븐에서 로더와 라이브러리를 받아(SHA-1·크기 검사) 바닐라 실행 정보에 합친다.

## 빌드

```sh
cargo test -p dl-core
cargo run -p dl-app            # 개발 실행
cargo build --release -p dl-app
```

Windows 배포 파일(설치 파일·포터블 zip):

```powershell
cargo build --release -p dl-app
powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1   # target/release/bundle/
```

- `.cargo/config.toml`이 Windows에서 C/C++ 런타임을 exe 안에 넣는다(`+crt-static`). 그래서 Visual C++ 재배포 패키지가 없는 PC에서도 바로 실행된다.
- 설치 파일은 NSIS(`packaging/windows/installer.nsi`)로 만든다. 현재 사용자에게만 설치하므로 관리자 권한이 필요 없고, 지워도 플레이어 데이터는 남는다.
- 포터블 zip은 exe 옆에 `portable` 파일이 있어 데이터를 `data\`에 둔다.

Linux는 Freya가 요구하는 패키지가 필요하다(`.github/workflows/build.yml` 참고). 개발·시험 중에는 `DL_DATA_DIR` 환경 변수로 데이터 폴더를 따로 지정해 실제 사용자 데이터를 건드리지 않는다.

## Code signing policy

Windows 릴리스는 [SignPath Foundation](https://signpath.org)의 무료 오픈소스 서명으로 서명한다(신청 중). 서명 범위·승인자·개인정보 처리: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)

## 라이선스

[GNU GPL v3.0 only](LICENSE)에 **7조 추가 조항**([NOTICE](NOTICE))을 더해 배포한다.

- 이 코드를 고치거나 바탕으로 만든 프로그램을 배포하면 그 프로그램도 GPL-3.0으로 소스를 공개해야 한다.
- **"Powered by Dot. Launcher & Dot. Core"** 문구를 프로그램의 정보(About) 화면과 README에 그대로 남겨야 한다 (7조 b).
- 수정판은 다른 이름을 쓰고 Dot Launcher의 수정판임을 밝혀야 하며, 공식 Doteuu 배포처럼 보이게 하면 안 된다 (7조 c).
- "dot.", "Dot Launcher", "Dot. Core", "Doteuu" 이름과 로고의 사용권은 주지 않는다 (7조 e).
- 공식 빌드의 Microsoft 앱 ID는 소스에 없다. 직접 빌드해 배포하려면 자기 앱을 등록·승인받아야 한다.

Powered by Dot. Launcher & Dot. Core

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
