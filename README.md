# Dot Launcher

**dot.** 생태계의 플레이어용 마인크래프트 **서버 런처** — 서버 관리자가 정해 둔 서버 목록에서 골라, 그 서버가 정한 모드·설정을 자동으로 맞추고 접속한다. Java 서버와 Bedrock 서버를 한 화면에서 다룬다.

- 상태: 개발 초기 (서버 목록·설정). 아직 게임을 실행하지 않는다.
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

## 서버 목록 지정 (관리자)

런처는 관리자가 정한 `distribution.json`(Core 배포 명세 v1)만 읽는다. 플레이어는 서버를 추가하지 않는다. 찾는 순서:

1. 환경 변수 `DL_DISTRIBUTION` — 개발·시험용 (https 주소 또는 로컬 파일, 예: `dev/distribution.json`)
2. 실행 파일 옆 `launcher.json` — `{ "distribution": "https://example.com/distribution.json" }`
3. 빌드할 때 넣은 `DL_DISTRIBUTION_URL` 환경 변수

마지막으로 받은 목록은 데이터 폴더에 저장해 두고, 인터넷이 안 되면 그 목록을 보여 준다.

## 개발용으로 실행해 보기 (Windows)

```powershell
pwsh -File dev/run-dev.ps1 -Build
```

개발용 서버 목록(`dev/distribution.json`), 시험용 공지(`dev/notices/`), 상태 응답 시험 서버(`dev/fake_status.py`, Python 필요)로 실행한다. 런처 데이터는 임시 폴더에만 쓴다.

## 빌드

```sh
cargo test -p dl-core
cargo run -p dl-app            # 개발 실행
cargo build --release -p dl-app
```

Linux는 Freya가 요구하는 패키지가 필요하다(`.github/workflows/build.yml` 참고). 개발·시험 중에는 `DL_DATA_DIR` 환경 변수로 데이터 폴더를 따로 지정해 실제 사용자 데이터를 건드리지 않는다.

## 라이선스

[GNU GPL v3.0 only](LICENSE)에 **7조 추가 조항**([NOTICE](NOTICE))을 더해 배포한다.

- 이 코드를 고치거나 바탕으로 만든 프로그램을 배포하면 그 프로그램도 GPL-3.0으로 소스를 공개해야 한다.
- **"Powered by Dot. Launcher & Dot. Core"** 문구를 프로그램의 정보(About) 화면과 README에 그대로 남겨야 한다 (7조 b).
- 수정판은 다른 이름을 쓰고 Dot Launcher의 수정판임을 밝혀야 하며, 공식 Doteuu 배포처럼 보이게 하면 안 된다 (7조 c).
- "dot.", "Dot Launcher", "Dot. Core", "Doteuu" 이름과 로고의 사용권은 주지 않는다 (7조 e).
- 공식 빌드의 Microsoft 앱 ID는 소스에 없다. 직접 빌드해 배포하려면 자기 앱을 등록·승인받아야 한다.

Powered by Dot. Launcher & Dot. Core

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
