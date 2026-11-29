# 도트 런처를 내 서버에 쓰기

> 처음이라면 [README의 "서버 관리자: 내 서버에 쓰기"](../../README.md#2-서버-관리자-내-서버에-쓰기)부터 보세요. 화면을 따라 하는 단계별 안내가 있어요.

도트 런처는 **고치지 않고 그대로** 쓸 수도 있고, 내 서버 이름·색으로 **바꿔서 빌드**할 수도 있어요. 대부분은 첫 번째로 충분해요.

## 1. 그대로 쓰기 (빌드 필요 없음)

### 플레이어
1. 공식 도트 런처를 받아 실행해요.
2. 처음 화면(또는 **설정 → 서버 목록**)에 서버 관리자에게 받은 주소를 한 줄 넣어요.
   예: `https://example.github.io/dot-dist/distribution.json`
3. **불러오기**를 누르면 그 서버들이 홈에 보여요. 주소는 설정에 저장돼요.

### 서버 관리자
- **서버 목록 만들기**: 도트 퍼블리셔로 서버를 만들고 게시하면 `distribution.json` 주소가 나와요. 손으로 만들 때는 Doteuu Core의 배포 명세 v1을 따라요.
- **꾸미기 (빌드 없이)**: `distribution.json`의 `branding.accentColor`로 강조색을 바꿀 수 있어요. 배경과 대비가 3:1 이상일 때만 쓰여요. 서버 아이콘과 배경 슬라이드는 서버마다 `icon`·`banners`로 정해요(도트 퍼블리셔의 "런처 꾸미기").
  ```json
  "branding": { "accentColor": "#3A6EA5" }
  ```
- **주소를 미리 넣어 나눠 주기**: 공식 런처 실행 파일 옆에 `launcher.json`을 두고 함께 묶어 배포하면, 플레이어는 주소를 넣지 않아도 돼요.
  ```json
  { "distribution": "https://example.github.io/dot-dist/distribution.json" }
  ```
  이 파일이 있으면 설정의 주소 칸은 바꿀 수 없게 보여요(관리자가 정한 주소).
- **알아 둘 점**: 서버 목록 주소와 그 안의 접속 주소는 런처를 가진 사람이면 누구나 볼 수 있어요(비밀이 아니에요). 접속 주소에는 집 IP 대신 도메인을 쓰세요.

## 2. 바꿔서 빌드하기

### 고칠 곳은 한 파일: `crates/dl-core/src/brand.rs`
| 값 | 뜻 |
| --- | --- |
| `NAME`, `NAME_KO` | 창 제목·정보 화면의 이름 |
| `LOGO_SVG` | 위쪽 막대 왼쪽의 로고. `crates/dl-core/assets/wordmark.svg`를 내 로고로 바꿔요(글자는 `currentColor`, 강조색 자리는 `#ACCENT`) |
| `DATA_ORG`, `DATA_NAME` | 데이터 폴더와 OS 자격 증명 이름 — 공식 런처와 섞이지 않게 **꼭 바꾸세요** |
| `USER_AGENT` | 다운로드할 때 알리는 프로그램 이름 |
| `ACCENT_LIGHT`, `ACCENT_DARK` | 강조색(밝은·어두운 테마) |
| `ATTRIBUTION` | **바꾸거나 지우면 안 돼요** (아래 라이선스) |

### 저장소에 남기면 안 되는 값은 `.env`에
저장소 맨 위의 `.env.example`을 `.env`로 복사해 채워요. `.env`는 커밋되지 않아요.
| 키 | 뜻 |
| --- | --- |
| `DL_DISTRIBUTION_URL` | 이 빌드가 따를 서버 목록 주소(넣으면 플레이어가 바꿀 수 없어요) |
| `DL_MS_CLIENT_ID` | 내가 등록한 Microsoft 앱 ID — [MICROSOFT_LOGIN_SETUP.md](MICROSOFT_LOGIN_SETUP.md) |

- Microsoft 앱 ID는 Mojang의 승인을 받은 앱이어야 마인크래프트 로그인이 돼요. 승인 전이라면 공식 런처를 그대로 쓰는 편이 쉬워요.

### 빌드
```
cargo build --release -p dl-app
```
결과: `target/release/dot-launcher.exe` (다른 PC에서 추가 설치 없이 실행돼요).

설치 파일과 포터블 zip은 이어서 `powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1`로 만들어요(`target/release/bundle/`).
- 아이콘: `crates/dl-app/assets/dot-launcher.ico`를 내 아이콘으로 바꿔요(파일 정보는 `dot-launcher.rc`).
- 설치 파일의 이름·설치 폴더: `packaging/windows/installer.nsi` 위쪽의 `APP_NAME`·`APP_NAME_KO`·`APP_KEY`를 `brand.rs`와 같이 바꿔요.

## 3. 라이선스 (꼭 지켜야 할 것)
도트 런처는 GPL-3.0과 추가 조항(`NOTICE`)을 따라요. 고친 런처를 다른 사람에게 줄 때는:
- **출처 표시**: 정보 화면과 README에 `Powered by Dot. Launcher & Dot. Core`를 그대로 보여요(`brand.rs`의 `ATTRIBUTION`).
- **다른 이름**: 원래 도트 런처나 Doteuu의 공식 배포처럼 보이게 하지 말고, 프로그램 이름을 바꾸고 고쳤다는 것을 밝혀요.
- **소스 공개**: 받은 사람이 고친 소스를 얻을 수 있게 해요(GPL).
- **상표 없음**: Doteuu·dot. 이름과 로고를 쓸 권리는 주어지지 않아요.
- 마인크래프트 공식 제품이 아니며 Mojang·Microsoft와 관련이 없다는 안내를 지우지 마세요.
