//! 내 서버용 런처로 바꿀 때 고치는 곳 — **이 파일 하나**예요. 안내: docs/guides/CUSTOMIZE.md
//!
//! 고치지 않아도 돼요: 공식 런처를 그대로 받아 설정에서 서버 목록 주소 한 줄만 넣으면 어느 서버든 쓸 수 있고,
//! 서버 목록(`distribution.json`)의 `branding`으로 이름·강조색·로고·배경을 다시 빌드하지 않고 바꿀 수 있어요.
//!
//! 저장소에 남기면 안 되는 값은 여기에 쓰지 않아요. 서버 목록 주소(`DL_DISTRIBUTION_URL`)와
//! Microsoft 앱 ID(`DL_MS_CLIENT_ID`)는 저장소 맨 위 `.env`에 적어요(`.env.example` 참고, 커밋되지 않음).

/// 창 제목과 정보 화면에 보일 이름
pub const NAME: &str = "Dot Launcher";
/// 한국어 화면에 보일 이름
pub const NAME_KO: &str = "도트 런처";
/// 위쪽 막대 왼쪽의 로고 (SVG, `crates/dl-core/assets/wordmark.svg`). 그 파일을 내 로고로 바꾸세요.
/// `currentColor`는 테마 글자색, `#ACCENT`는 강조색으로 바뀌어 그려지고, 높이에 맞춰 크기가 정해져요.
pub const LOGO_SVG: &str = include_str!("../assets/wordmark.svg");

/// 데이터 폴더와 OS 자격 증명(로그인 정보) 이름. 공식 런처와 함께 설치해도 섞이지 않게
/// 내 런처 이름으로 바꾸세요. 한 번 배포한 뒤 바꾸면 플레이어가 다시 로그인해야 해요.
pub const DATA_ORG: &str = "Doteuu";
pub const DATA_NAME: &str = "Dot Launcher";

/// 다운로드할 때 서버에 알리는 프로그램 이름 (영문·숫자·`-`)
pub const USER_AGENT: &str = concat!("DotLauncher/", env!("CARGO_PKG_VERSION"));

/// 강조색 (R, G, B): 밝은 테마용, 어두운 테마용. 버튼·선택 표시·점에 쓰여요.
/// 서버 목록의 `branding.accentColor`가 있으면 그 색이 이것보다 우선해요.
pub const ACCENT_LIGHT: (u8, u8, u8) = (75, 122, 53);
pub const ACCENT_DARK: (u8, u8, u8) = (143, 192, 112);

/// GPL-3.0 §7 추가 조항(저장소의 NOTICE): 고친 런처도 정보 화면에 이 문구를 보여야 해요. 지우지 마세요.
pub const ATTRIBUTION: &str = "Powered by Dot. Launcher & Dot. Core";
