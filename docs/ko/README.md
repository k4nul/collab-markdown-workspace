# Collab Markdown Workspace 한국어 안내

이 문서는 로컬 실행과 보안 경계를 위한 한국어 요약입니다. 최신 상세 설명은
[원본 README](../../README.md)를 기준으로 합니다.

## 목적

Collab Markdown Workspace는 인증된 소규모 팀이 Markdown 페이지를 실시간으로 공동 편집하는
비공개 워크스페이스입니다. React/Tiptap/Yjs 프런트엔드와 Rust/Axum/Yrs 백엔드가 문서,
세션, 협업 snapshot과 접근 제어를 함께 처리합니다.

## 빠른 시작

백엔드는 loopback에서 실행하며 32자 이상의 임의 관리 token이 필요합니다.

```bash
cd Back-End
export API_TOKEN="$(openssl rand -hex 32)"
printf 'Local login token: %s\n' "$API_TOKEN"
cargo run
```

다른 터미널에서 프런트엔드를 시작합니다.

```bash
cd Front-End
npm ci
VITE_API_BASE_URL=http://localhost:4000/api \
VITE_WS_URL=ws://localhost:4000 \
npm run dev
```

기본 로컬 사용자는 `local-admin`이며, 백엔드를 시작하기 전에 출력한 `API_TOKEN`으로 로그인합니다.

## 주요 기능

- 안전하게 렌더링되는 실시간 Markdown 공동 편집, awareness와 reconnect
- 문서 생성·이름 변경·검색, 원자적 snapshot 저장, 팀 단위 휴지통·복원
- text, number, select, checkbox, date 속성을 갖는 페이지 기반 database
- 문서·block 댓글, 답글·해결, 팀원 mention과 activity inbox
- 문서 권한 상속과 block별 viewer/editor override
- REST, WebSocket, 검색, 댓글, activity와 database 참조 전반의 접근 제어

## 설정·운영·안전

`COLLAB_MEMBERS="alex:team-a,bea:team-a"` 형식으로 로컬 다중 사용자를 선택적으로 구성할 수
있습니다. 세션은 opaque HttpOnly cookie를 사용하고, 백엔드는 non-loopback bind와 허용되지
않은 browser origin을 거부합니다. 로컬 token 구성과 데이터 저장소는 운영용 사용자 관리나
credential store가 아니며 공용 인터넷에 노출하지 마세요.

## 검증

```bash
git diff --check
node scripts/validate-project.mjs
cd Front-End && npm run build && npm run lint && npm run test && npm run typecheck
cd ../Back-End && cargo test
```

저장소 루트의 `bash scripts/verify-realtime.sh`는 두 사용자 동기화와 재연결을,
`bash scripts/run-e2e.sh`는 owner·teammate·outsider 브라우저 흐름을 검증합니다.
