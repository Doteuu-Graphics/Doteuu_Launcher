# Microsoft 로그인 준비 — 앱 등록과 Minecraft API 승인 신청

> 문서 종류: 가이드 · 확인일: 2026-11-28 · 대상: 도트 런처를 빌드해 배포하는 사람(공식 빌드 관리자, 포크 개발자)
> 이 일은 **한 번만** 하면 된다. 플레이어는 할 필요가 없다.

도트 런처는 플레이어의 Microsoft 계정으로 로그인해 Minecraft 토큰을 받는다(Microsoft OAuth → Xbox Live → XSTS → Minecraft Services). 그러려면 런처를 Microsoft에 **앱으로 등록**하고, 그 앱이 Minecraft API를 쓸 수 있도록 **모장(Mojang) 승인**을 받아야 한다.

| 단계 | 어디서 | 걸리는 시간 |
| --- | --- | --- |
| 1. 앱 등록 | Microsoft Entra 관리 센터 | 10분 |
| 2. 승인 신청 | 모장 신청 양식 | 신청 10분 + **검토 기간(공식 안내 확인 못 함 — 넉넉히 잡는다)** |
| 3. 확인 | 도트 런처 로그인 시험 | 승인 후 |

---

## 1. Microsoft Entra에 앱 등록

### 준비물
- 등록과 관리를 맡을 Microsoft 계정(개인 계정 가능). 이 계정이 앱의 소유자가 된다.
- Microsoft 문서는 "활성 Azure 구독"과 "애플리케이션 개발자" 이상 역할을 전제로 적고 있고, 기본 디렉터리(Default Directory)를 써도 된다고 한다. 개인 계정으로 들어가면 기본 디렉터리가 만들어지는지, 구독·요금이 필요한지는 **이번에 확인하지 못했다.** 화면이 구독을 요구하면 무료 체험 구독으로 진행하고, 앱 등록 자체에 요금이 붙는지 화면의 안내를 확인한다.

### 순서
1. <https://entra.microsoft.com> 에 로그인한다. (Azure 포털 <https://portal.azure.com> → "앱 등록"으로 가도 같은 화면이다.)
2. **Entra ID → 앱 등록(App registrations) → 새 등록(New registration)**.
3. 입력:
   - **이름**: `Dot Launcher` (로그인 동의 화면에 플레이어에게 보인다)
   - **지원되는 계정 유형**: **개인 Microsoft 계정만(Personal Microsoft accounts only)**
     — Minecraft 계정은 개인 계정이고, 로그인은 `consumers` 엔드포인트를 쓴다. 회사·학교 계정은 Minecraft 로그인에 쓸 수 없다.
   - **리디렉션 URI**: 플랫폼 **"퍼블릭 클라이언트/네이티브(모바일 및 데스크톱)"**, 값 **`http://localhost`**
     — 도트 런처는 시스템 브라우저로 로그인하고 루프백 주소로 결과를 받는다(Microsoft 문서: 시스템 브라우저를 쓰는 앱은 정확히 `http://localhost`).
4. **등록(Register)**. 개요 화면의 **애플리케이션(클라이언트) ID**를 적어 둔다. (테넌트 ID는 필요 없다.)
5. 왼쪽 **인증(Authentication)**:
   - "모바일 및 데스크톱 애플리케이션"에 `http://localhost`가 있는지 확인한다(3단계에서 안 넣었으면 **플랫폼 추가**로 넣는다).
   - **고급 설정 → 퍼블릭 클라이언트 흐름 허용(Allow public client flows) = 예(Yes)** → **저장**.
     기기 코드 로그인(다른 기기에서 코드 입력)도 이 설정이 있어야 한다.
6. **클라이언트 암호(Client secret)는 만들지 않는다.** 데스크톱 앱은 퍼블릭 클라이언트이고, Microsoft 문서상 퍼블릭 클라이언트는 암호를 쓰면 안 된다.
7. **API 권한**은 기본값(User.Read)으로 둔다. Minecraft 로그인에 필요한 범위 `XboxLive.signin offline_access`는 런처가 로그인 요청에 직접 넣는다. 포털에 따로 추가해야 하는지는 확인하지 못했다 — 3단계 시험에서 오류가 나면 그때 추가한다.

### 클라이언트 ID 보관 (중요 — 공개 저장소 규칙)
- 클라이언트 ID는 비밀번호는 아니지만, **공식 빌드의 ID는 저장소에 커밋하지 않는다**(ECOSYSTEM §6). 포크가 우리 ID를 무심코 쓰지 않게 하기 위해서다.
- 도트 런처 저장소의 `.env`(커밋 안 됨)에 `DL_MS_CLIENT_ID=<클라이언트 ID>`로 적어 두면 빌드할 때 넣는다(L1-4에서 구현). 저장소에는 `.env.example`만 둔다.
- 포크 개발자는 이 가이드대로 **자기 앱을 따로 등록**해 자기 ID를 쓴다.

## 2. 모장에 Minecraft API 사용 승인 신청

새로 등록한 앱은 그대로는 Minecraft 서비스(`api.minecraftservices.com`)에 로그인할 수 없다. 승인 전에는 마지막 단계(`login_with_xbox`)에서 **403 오류**가 난다(minecraft.wiki "Microsoft authentication").

1. 신청 양식: <https://aka.ms/mce-reviewappid> (Microsoft Forms로 연결된다)
   - 관련 공식 안내: help.minecraft.net 문서 16254801392141 — 이번에는 페이지가 열리지 않아 **양식 항목·검토 기간·조건을 확인하지 못했다.** 신청 전에 이 안내를 먼저 읽는다.
2. 준비해 두면 좋은 것(일반적으로 묻는 정보, 양식에서 확인):
   - 앱(클라이언트) ID
   - 앱 이름과 설명: "dot. 생태계의 서버 런처. 관리자가 정한 서버의 모드·설정을 맞추고 정품 계정으로 접속한다"
   - 웹사이트: `https://doteuu.com`
   - 연락처 이메일(관리자 본인 확인용 — 저장소·문서에는 적지 않는다)
   - 오픈 소스 저장소 주소(공개 후)
   - 정품 계정만 지원하고 계정 정보·토큰을 Doteuu 서버로 보내지 않는다는 점(토큰은 각 PC의 OS 보호 저장소에만 둔다)
3. 제출 후 기다린다. 승인 알림이 어떻게 오는지도 확인하지 못했으므로, **3단계 시험으로 직접 확인**한다.

## 3. 승인 확인

- 도트 런처 L1-4(로그인)가 만들어지면 계정 화면에서 로그인해 본다.
  - 로그인과 Xbox 단계는 되는데 마지막에 **403** → 아직 승인 전.
  - 프로필(이름·UUID)이 보이면 → 승인 완료.
- 그 전에 확인하고 싶으면 개발용 시험 도구로 같은 흐름을 호출해 본다(L1-4에서 함께 만든다).

## 4. 알아 둘 오류 (minecraft.wiki 기준, 공식 아님)

| XErr 코드 | 뜻 | 런처 안내 |
| --- | --- | --- |
| 2148916233 | Xbox 계정이 없음 | Xbox 프로필을 먼저 만들게 안내 |
| 2148916235 | 지원하지 않는 국가 | 안내 |
| **2148916236 / 2148916237** | **성인 인증 필요(한국)** | 한국 계정은 Xbox 페이지에서 성인 인증을 해야 할 수 있음 — 한국 사용자 대상이라 중요 |
| 2148916238 | 자녀 계정(가족 그룹에 추가 필요) | 위키상 직접 등록한 앱에서만 나는 오류 |
| 2148916227 | 정지된 계정 | 안내 |

## 5. 런처가 쓰는 주소 (구현 참고)

| 단계 | 주소 |
| --- | --- |
| 로그인(PKCE) | `https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize` → `…/token`, 범위 `XboxLive.signin offline_access` |
| 기기 코드(대안) | `https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode` |
| Xbox Live | `https://user.auth.xboxlive.com/user/authenticate` |
| XSTS | `https://xsts.auth.xboxlive.com/xsts/authorize` (RelyingParty `rp://api.minecraftservices.com/`) |
| Minecraft | `https://api.minecraftservices.com/authentication/login_with_xbox`, `/entitlements/mcstore`, `/minecraft/profile` |

## 6. 출처 (2026-11-28 확인)
- Microsoft Learn: Register an application (2026-05-14), Desktop app configuration, OAuth 2.0 authorization code flow (2026-01-09), Device code flow (2025-01-04)
- minecraft.wiki: Microsoft authentication (커뮤니티 문서 — 승인 필요·403·XErr 코드의 출처)
- 확인 못 함: help.minecraft.net 승인 안내 원문, 신청 양식 항목, 검토 기간, Azure 비용, 포털의 API 권한 추가 필요 여부
