# Microsoft 로그인 준비 — 앱 등록, Minecraft API 승인 신청, 런처 연동

> 문서 종류: 가이드 · 확인일: 2026-11-28 · 대상: 도트 런처를 빌드해 배포하는 사람(공식 빌드 관리자, 포크 개발자)
> 이 일은 **한 번만** 하면 된다. 플레이어는 할 필요가 없다.

도트 런처는 플레이어의 Microsoft 계정으로 로그인해 Minecraft 토큰을 받는다. 그러려면 두 가지가 필요하다.

1. 런처를 Microsoft에 **앱으로 등록**한다(Microsoft Entra).
2. 그 앱이 Minecraft API를 쓸 수 있게 **Mojang의 승인**을 받는다(AppID Review 양식). 승인 전에는 로그인 마지막 단계에서 403이 난다.

| 단계 | 어디서 | 걸리는 시간 |
| --- | --- | --- |
| 0. 준비물 모으기 | 이 문서 §1 | 10분 |
| 1. 앱 등록 | Microsoft Entra 관리 센터 | 10분 |
| 2. 승인 신청 | Mojang AppID Review 양식 | 10분 + **검토는 매주 진행** (언제 끝나는지는 공지되지 않음) |
| 3. 승인 확인 | 도트 런처 로그인 시험 | 승인 후 |

---

## 1. 준비물 체크리스트

| 항목 | 내용 | 비고 |
| --- | --- | --- |
| Microsoft 계정 | 앱을 등록·관리할 계정 (개인 계정 가능) | 이 계정이 앱 소유자가 된다 |
| 연락 이메일 | **위 계정과 같은 이메일**을 쓴다 | 양식 안내: "Azure Portal의 정보와 대조해 확인한다" |
| 애플리케이션(클라이언트) ID | 앱 등록 후 개요 화면 | GUID. 공식 빌드의 값은 저장소에 커밋하지 않는다(§5) |
| **디렉터리(테넌트) ID** | 앱 등록 후 개요 화면 | GUID. **새 앱 승인에는 필수** |
| 앱 이름 | `Dot Launcher` | 이름에 Mojang, Minecraft, Microsoft, Live, Xbox, Discord, Hypixel을 넣으면 안 된다 |
| 웹사이트 | `https://doteuu.com` | 앱을 설명하는 페이지 |
| 승인 사유(Justification) | §3.2의 예시 문구 | 사유가 없으면 검토하지 않는다 |
| (권장) 공개 저장소 주소 | 런처 저장소를 공개했다면 그 주소 | 공개 전이면 생략 |

> 연락 이메일·ID 같은 개인 값은 저장소·문서에 적지 않는다. 신청할 때 양식에만 넣는다.

## 2. Microsoft Entra에 앱 등록

1. <https://entra.microsoft.com> 에 로그인한다. (Azure 포털 <https://portal.azure.com> → "앱 등록"도 같은 화면)
   - 처음 들어가면 기본 디렉터리(Default Directory)가 쓰인다. 구독·요금을 요구하는 화면이 나오면 그 안내를 확인한다(앱 등록 자체의 비용은 이번에 확인하지 못했다).
2. **Entra ID → 앱 등록(App registrations) → 새 등록(New registration)**
3. 입력:
   - **이름**: `Dot Launcher` (로그인 동의 화면에 플레이어에게 보인다)
   - **지원되는 계정 유형**: **개인 Microsoft 계정만(Personal Microsoft accounts only)** — Minecraft 계정은 개인 계정이고 런처는 `consumers` 엔드포인트를 쓴다
   - **리디렉션 URI**: 플랫폼 **"퍼블릭 클라이언트/네이티브(모바일 및 데스크톱)"**, 값 **`http://localhost`**
4. **등록**. 개요 화면에서 **애플리케이션(클라이언트) ID**와 **디렉터리(테넌트) ID**를 적어 둔다.
5. 왼쪽 **인증(Authentication)**:
   - "모바일 및 데스크톱 애플리케이션"에 `http://localhost`가 있는지 확인(없으면 **플랫폼 추가**)
   - **고급 설정 → 퍼블릭 클라이언트 흐름 허용(Allow public client flows) = 예** → **저장** (기기 코드 로그인에도 필요)
6. **클라이언트 암호(Client secret)는 만들지 않는다.** 데스크톱 앱은 퍼블릭 클라이언트라 암호를 쓰지 않는다.
7. **API 권한**은 기본값(User.Read) 그대로 둔다. 런처는 로그인 요청에 `XboxLive.signin offline_access` 범위를 직접 넣는다. (포털에서 따로 추가해야 하는지는 확인하지 못했다 — 승인 뒤 시험에서 오류가 나면 그때 추가)

## 3. Mojang에 Minecraft API 사용 승인 신청

- 공식 안내: help.minecraft.net "Java Edition Game Service API Review or Application Process"(문서 16254801392141) — 새 앱은 Mojang이 직접 검토해 허용 목록에 넣는다. 피싱 같은 악용을 막기 위한 절차다.
- 양식: <https://aka.ms/mce-reviewappid> (Microsoft Forms "AppID Review")
- 양식이 요구하는 조건: Minecraft EULA와 이용 가이드라인(<https://aka.ms/mcusageguidelines>)을 지킬 것. **게임 실행·서버 접속 전에 반드시 로그인과 게임 소유 확인을 할 것.** 인증·소유 확인을 우회하거나 끄는 앱은 승인하지 않으며, 서버 설정과 상관없이 적용된다.
- 검토는 매주 한다. **여러 번 제출해도 빨라지지 않는다** — 한 번만 낸다.

### 3.1 양식 항목 (2026-11-28 확인)

| # | 항목 | 넣을 값 |
| --- | --- | --- |
| 1 | EULA·이용 가이드라인을 읽고 이해했는가 | Yes (실제로 읽고 고른다) |
| 2 | Contact Information | 앱을 등록한 계정의 이메일 |
| 3 | 요청 종류 | New AppID for Approval |
| 4 | Application Name | `Dot Launcher` |
| 5 | Application ID | 클라이언트 ID (GUID, 한 번에 하나) |
| 6 | Tenant ID | 테넌트 ID (GUID, 새 앱은 필수) |
| 7 | Associated website or domain | `https://doteuu.com` |
| 8 | Justification | §3.2 문구 |
| 9 | Any other information | 공개 저장소 주소(있으면), 토큰 처리 방식 요약 |

### 3.2 Justification 예시 (영어로 낸다)

> Dot Launcher is a desktop launcher (Windows, macOS, Linux) for players of community Minecraft servers run with the dot. tools (doteuu.com). It signs players in with their own Microsoft account (authorization code flow with PKCE through the system browser, loopback redirect), checks game ownership through the Minecraft Services entitlements endpoint, and starts the official game with the player's own profile. It needs the Java Edition game service APIs (login_with_xbox, entitlements/mcstore, minecraft/profile) only for this sign-in and ownership check. The launcher never offers play without sign-in and ownership, never bypasses authentication on any server, and never sends account data or tokens to our servers; refresh tokens are kept only in the operating system's protected credential store on the player's PC.

### 3.3 이용 가이드라인에서 런처가 지킬 것
- Mojang·Microsoft와 관련된 공식 제품처럼 보이지 않게 한다. 런처 설정의 "정보"와 README에 비공식 고지 문구를 둔다(이미 반영).
- 앱 이름·아이콘에 Minecraft 로고·상표를 쓰지 않는다.

## 4. 승인 확인
- 런처 L1-4(로그인)가 만들어지면 계정 화면에서 로그인해 본다.
  - Microsoft·Xbox 단계는 되는데 마지막 `login_with_xbox`에서 **403** → 아직 승인 전
  - 프로필(이름·UUID)이 보이면 → 승인 완료
- 승인 알림이 어떻게 오는지는 공지되지 않았다. 시험으로 직접 확인한다.

## 5. 런처 연동 방식 (L1-4 설계)

### 5.1 로그인 흐름
```
런처 ──(시스템 브라우저)──> login.microsoftonline.com/consumers  … 플레이어가 로그인·동의
  <── http://localhost:<임의 포트>/?code=…&state=…  (런처가 잠깐 여는 루프백 서버)
런처 ──code + PKCE verifier──> /token                → Microsoft 접근·갱신 토큰
     ──> user.auth.xboxlive.com/user/authenticate    → Xbox Live 토큰 (+ 사용자 해시 uhs)
     ──> xsts.auth.xboxlive.com/xsts/authorize       → XSTS 토큰 (RelyingParty rp://api.minecraftservices.com/)
     ──> api.minecraftservices.com/authentication/login_with_xbox  → Minecraft 접근 토큰 (약 24시간)
     ──> /entitlements/mcstore                        → 게임 소유 확인 (없으면 실행 불가)
     ──> /minecraft/profile                           → 이름·UUID·스킨
```
- **PKCE(S256) + state**로 가로채기를 막는다. 루프백은 `127.0.0.1`의 임의 빈 포트에서 한 번만 받고 바로 닫는다.
- **기기 코드 흐름**(`/devicecode`)을 대안으로 둔다: 브라우저를 열 수 없는 환경에서 다른 기기로 코드를 입력.
- 클라이언트 암호는 쓰지 않는다(퍼블릭 클라이언트).

### 5.2 토큰 보관과 갱신
| 토큰 | 보관 | 수명·갱신 |
| --- | --- | --- |
| Microsoft 갱신 토큰 | **OS 보호 저장소**(Windows 자격 증명 관리자, macOS 키체인, Linux Secret Service)만 | 실행할 때 새 접근 토큰을 받는다. 거부되면 다시 로그인 |
| Microsoft·Xbox·XSTS 토큰 | 메모리에만 | 필요할 때 다시 받는다 |
| Minecraft 접근 토큰 | 메모리에만 (게임 실행 인자로만 넘김) | 약 24시간, 만료되면 갱신 토큰으로 다시 받는다 |
| 프로필(이름·UUID) | 런처 설정 파일 (표시용, 비밀 아님) | 로그인할 때마다 갱신 |

- 토큰은 로그·오류 메시지·충돌 보고에 남기지 않는다. Doteuu 서버나 다른 곳으로 보내지 않는다.
- 여러 계정은 계정별로 저장소 항목을 나눈다. 로그아웃하면 그 항목을 지운다.

### 5.3 게임 실행과 정품 확인
- `entitlements/mcstore`에 게임이 없으면 **실행 버튼을 막는다**. 오프라인(무인증) 플레이 모드는 두지 않는다 — 승인 조건이며, 서버가 `online-mode=false`(프록시 뒤 서버)여도 마찬가지다.
- 실행할 때 공식 실행 인자 `--username`, `--uuid`, `--accessToken`, `--userType msa`, `--xuid`, `--clientId`로 넘긴다(L2에서 버전 JSON의 인자 템플릿에 채운다).

### 5.4 클라이언트 ID 넣기
- 공식 빌드의 클라이언트 ID는 저장소에 커밋하지 않는다(ECOSYSTEM §6). 빌드하는 사람의 `.env`(커밋 안 됨)에 `DL_MS_CLIENT_ID=<클라이언트 ID>`를 적고, 빌드할 때 `option_env!("DL_MS_CLIENT_ID")`로 넣는다. 저장소에는 `.env.example`만 둔다.
- CI 배포 빌드는 저장소 비밀값(Secrets)에서 같은 이름으로 넣는다.
- ID 없이 빌드하면 계정 화면이 "이 빌드에는 Microsoft 로그인이 설정되지 않았습니다"를 보여 주고, 서버 목록·상태·공지 같은 나머지 기능은 그대로 쓴다.
- 포크 개발자는 이 가이드대로 **자기 앱을 따로 등록·승인**받아 자기 ID를 쓴다.

### 5.5 화면
- 상단 계정 칩 → 계정 화면: 로그인(브라우저) / 기기 코드로 로그인 / 계정 목록·전환 / 로그아웃
- 로그인 중: "브라우저에서 로그인을 마쳐 주세요" + 취소. 5분 동안 응답이 없으면 끝낸다.
- 실패 안내는 §6 오류 표의 문구를 쓴다.

## 6. 알아 둘 오류 (minecraft.wiki 기준, 공식 아님)

| 상황 | 코드 | 런처 안내 |
| --- | --- | --- |
| 승인 전 앱 | `login_with_xbox` 403 | "이 런처는 아직 Minecraft 로그인 승인을 기다리고 있어요" |
| Xbox 계정 없음 | XErr 2148916233 | Xbox 프로필을 먼저 만들도록 안내 |
| 지원하지 않는 국가 | XErr 2148916235 | 안내 |
| **성인 인증 필요(한국)** | XErr 2148916236 / 2148916237 | 한국 계정은 Xbox 페이지에서 성인 인증이 필요할 수 있음 — 한국 사용자 대상이라 중요 |
| 자녀 계정 | XErr 2148916238 | 가족 그룹에 추가 필요 |
| 정지된 계정 | XErr 2148916227 | 안내 |
| 게임 미소유 | entitlements 비어 있음 | "이 계정에는 Minecraft: Java Edition이 없어요" |

## 7. 출처 (2026-11-28 확인)
- Microsoft Learn: Register an application, Desktop app configuration, OAuth 2.0 authorization code flow, Device code flow
- help.minecraft.net 16254801392141 "Java Edition Game Service API Review or Application Process" (확인함)
- AppID Review 양식 <https://aka.ms/mce-reviewappid> — 항목·조건 확인함 (제출하지 않음)
- Minecraft 이용 가이드라인 <https://aka.ms/mcusageguidelines>
- minecraft.wiki "Microsoft authentication" (커뮤니티 문서 — 403·XErr 코드의 출처)
- 확인 못 함: 검토 기간, Azure 비용, 포털의 API 권한 추가 필요 여부
