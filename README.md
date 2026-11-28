# Dot Launcher

**dot.** 생태계의 플레이어용 마인크래프트 **서버 런처** — 서버 관리자가 정해 둔 서버 목록에서 골라, 그 서버가 정한 모드·설정을 자동으로 맞추고 접속한다. Java 서버와 Bedrock 서버를 한 화면에서 다룬다.

- 상태: 개발 초기 (서버 목록·설정). 아직 게임을 실행하지 않는다.
- 플랫폼 목표: Windows x64 · macOS (Intel, Apple Silicon) · Linux x86_64
- 기술: Rust, UI는 [Freya](https://freyaui.dev) (Skia로 직접 그림, 웹뷰 없음)
- 생태계 원칙과 연동 계약: [Doteuu_Core](https://github.com/Doteuu-Graphics/Doteuu_Core)의 `docs/ECOSYSTEM.md`, 배포 명세 `docs/specs/MANIFEST_V1.md`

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

Designed and developed by Doteuu. Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
