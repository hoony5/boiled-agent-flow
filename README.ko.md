# BOILED Agent Flow

[English](README.md) · [아키텍처](ARCHITECTURE.ko.md) · [Architecture](ARCHITECTURE.md)

**하나의 에이전트와 다수의 에이전트가 수행하는 일의 본질은 같다. 차이는 실행 방식에 있다.**

에이전트 수는 능력의 척도가 아니다. 동등한 모델 역량·도구·권한·정보 접근과 충분한 실행 자원이 주어진다면, 다수의 에이전트가 분담하는 분해 가능한 작업을 단일 에이전트도 순차적으로 수행할 수 있다는 전제에서 출발한다. 역할은 책임의 구분이지 반드시 별도의 실행 인스턴스를 뜻하지 않는다.

기본은 단일 에이전트다. 병렬 실행, 컨텍스트 격리, 전문 자원 및 실제 독립 검토의 편익이 조율·통합 비용보다 클 때만 확장한다. 실행 수와 무관하게 작업 의존성, 합격 기준, 증거 요구사항 및 권한 경계를 유지한다. 독립 검증을 작업자의 자기평가로 대체하지 않는다.

이는 명시된 조건에서의 설계 가설이며 임의의 에이전트와 워크로드에서 품질·시간·비용·신뢰성이 같다는 실증 주장이 아니다. 동일 조건의 실제 측정으로 실행 구조를 결정한다.


## Agent Flow의 핵심 아키텍처

**Ballistic Plan · 재귀적 Grader · Role/Agent/Model 분리 · 증거 기반 실행**

> **목표 아키텍처:** 아래 내용은 전체 제어 구조의 설계 방향이다. 공개 v0.22.0이 에이전트를 실제로 기동한다는 의미가 아니다. 독립적으로 실행 가능한 공개 구현은 아래 [공개 범위](#공개-범위-v0220)에 명시한다.

### Ballistic — 실행 전에 전체 업무를 결정한다

Ballistic은 우리가 정의한 **버전 관리되는 최상위 업무 계약**이다. 이사(Director)는 사용자 목표에서 역산하여 가능한 대안과 실패 경로를 검토하고, 성공 기준(AC), 범위, 의존성, 책임, 제약, 요구 증거를 위임 전에 확정한다.

Ballistic이 고정하는 것은 **달성해야 할 결과**이지 모든 구현 절차가 아니다. 관리자는 위임 범위에서 세부 업무를 구체화하고, Worker는 방법을 선택하며 실패에 대응한다. 새 사실로 인해 상위 목표·범위·AC·공통 제약을 바꿔야 하면 근거를 이사에게 상향하여 계획의 새 버전을 확정한다. 이전 계획과 증거는 해당 버전에 귀속시켜 보존한다.


### 예측 가능한 궤적 — 물리 엔진에서 차용한 설계

물리 엔진에서 투사체의 궤적은 초기 조건과 운동 법칙에 의해 결정된다. Agent Flow도 같은 설계 원리를 지향한다. **실행 궤적을 사전에 예측하고, 실제 상태를 관측하며, 명시적인 법칙에 따라 편차를 보정한다.** Ballistic은 단순한 할 일 목록이 아니라 상태 기반 이산 사건 제어 모델을 목표로 한다.

| 물리 엔진 | Agent Flow |
|---|---|
| 초기 조건 | 버전 고정 계획·원본 스냅샷·검증 상태·가용 자원 |
| 목표 지점 | 최종 합격 기준(AC) |
| 궤적 | 의존성에 제약된 작업 상태·조건부 시간 구간·자원 사용 |
| 충돌 | 읽기/쓰기 충돌·계약 불일치·금지된 상태 전이 |
| 관측과 보정 | 근거가 있는 이벤트·예측 갱신·재작업 또는 승인된 재계획 |

동일한 계획·초기 상태·순서가 고정된 관측 이벤트를 입력하면 제어기는 동일한 상태를 재현할 수 있어야 한다. 모델 응답, 실제 소요 시간, 외부 부작용은 관측값이지 결정론적 운동 법칙이 아니다. 미확인 시간과 영향은 미확인으로 남기며 ETA·확률·진척률을 임의로 만들지 않는다.

[실행 궤적 모델과 검증](ARCHITECTURE.ko.md#예측-가능한-실행-궤적)에서 모델의 목표와 한계를 설명한다. 이번 공개본은 이를 뒷받침하는 기반 기능이며 실제 궤적 예측기나 물리 엔진을 포함하지 않는다.


### Role ≠ Agent ≠ Model

| 설계 요소 | 책임 |
|---|---|
| Director (이사) | 최상위 Ballistic 결정 및 전체 목표의 최종 수용 |
| Supervisor / Grader (관리자) | 위임 업무 구체화, 직속 하위 결과 검수, 재작업 관리, 통과 결과 상향 인계. 책임 범위마다 동일한 관리 구조 반복 |
| Worker (실행자) | 실제 산출물 제작·업무 수행·증거 제출 |
| Agent (에이전트) | 하나 또는 여러 논리적 역할을 수행하는 가변 실행 인스턴스 |
| Model (모델) | 직급에 고정하지 않고 업무에 따라 선택하는 추론 엔진 |

조직의 소유·책임 트리와 작업 의존 DAG는 별개다. 하나의 역할은 여러 작업을 담당할 수 있고, 하나의 Agent는 여러 역할을 순차적으로 수행할 수 있다. 다수 Agent는 독립 작업을 분담할 수 있다. **직급 수나 작업 수가 에이전트 수를 결정하지 않는다.**

### 증거 기반 검수·재작업 루프

다음은 **목표 오케스트레이션 구조**다.

```mermaid
flowchart TD
    G["사용자 목표"] --> D["Director: 전체 결정"]
    D --> B["Ballistic Plan: 버전 고정 계약"]
    B --> S["Supervisor: 세분화 및 위임"]
    S --> W["Worker: 실제 수행"]
    W --> E["산출물 및 증거"]
    E --> Q["Grader: 합격 기준 검증"]
    T["독립 테스트 및 QA"] --> Q
    Q -->|PASS| A["검증된 인계 및 최종 수용"]
    Q -->|REWORK| W
    Q -->|BLOCKED| H["보류"]
    Q -->|ESCALATE| D
```

제출은 합격이 아니며, 관리자 범위의 통과는 전체 업무 완료와 동일하지 않다. 독립 테스트·원본 근거·현재 계획 및 실행권 버전으로 수용 여부를 판단한다. 같은 작업자가 역할을 바꾸어 자기 결과를 검토하더라도 독립 검증으로 간주하지 않는다.

### 하나의 계약, 가변 실행 구조

```text
동일한 Ballistic Plan + 작업 DAG + 합격 기준

단일 Agent : 이사 → 관리자 → 실행자 → Grader (순차 역할 전환)
다중 Agent : 이사 → 관리자들 → 독립 작업자들 → Grader들

목표·권한·검증은 동일하다. 스케줄링만 다르다.
```

단일 인스턴스부터 시작한다. 실행 가능한 독립 작업이 있고 소유·쓰기 경계가 안전하며, 실측 이득이 컨텍스트 전달·조율·통합 비용보다 클 때만 동시 실행을 늘린다. 에이전트 수가 아니라 동일 조건의 대응 실험 결과로 실행 전략을 평가한다.

[상세 아키텍처](ARCHITECTURE.ko.md#목표-제어-구조-ballistic)에서 설계 계약과 실제 공개 기능의 경계를 설명한다.


## 공개 범위 (v0.22.0)

v0.21.0은 단일 선행 또는 단일 후속 구조 DAG의 정확한 우선순위 계산, 복사를 줄인 산출물 스냅샷, 독립 홀드아웃으로 평가하는 경험적 구간 후보, SSE 종료 검증을 제공한다. 일반 DAG도 중복 후손을 제외한 정확한 결과를 유지한다. 이는 공급자 독립적 계산 및 검증 기반이며, 실행 권한이나 실제 모델 품질의 증명이 아니다. [릴리스 검증 및 실측](docs/native-v0210-verification.md)을 참고한다.

기존 Agent Flow에서 독립적으로 분리한 공급자 중립 기반이다. 기본 오프라인 코어는 모델 호출·작업자 명령 실행·훅 설치를 수행하지 않는다. 별도 빌드한 Windows 프로세스 라이브러리는 호스트가 명시적으로 승인한 명령을 실행할 수 있지만, 전체 에이전트 런타임이나 권한 판정기는 아니다.

| 구성 | 책임 |
|---|---|
| `evidence: graph` | 작업 ID, 의존성 참조와 순환 여부 검증 |
| `ballistic: trajectory` | 결정론적 관측 재생·조건부 잔여 시간 구간·실측 비교 |
| `ballistic: capacity` | 작업자 수 제약을 반영한 고정 레인 스케줄링 |
| `ballistic: calibration` | 학습·검증 분리 예측 구간 보정 |
| `evidence: fencing` | 협력적 단일 호스트의 세대 및 오래된 실행권 검사. 원자적 할당과 인증은 호스트 책임 |
| `evidence: artifact` | 제한된 파일 읽기, 바이트 수 및 SHA-256 영수증 |
| `evidence: qa` | 별도로 관리하는 고정 합격 기준과 실제 파일 비교 |
| `evidence: reports` | SHA 고정 JUnit/TRX 및 정확한 합격 사례 ID 검사 |
| `evidence: paired` | 대응 실험의 합격 결과·지연·보고된 사용량 및 비용 비교. 미확인 값을 0으로 처리하지 않음 |
| `evidence: store / retrieval` | SQLite FTS5 기반 원본 문서 검색 및 바이트·줄·해시 근거 확인 |
| Native Skill Rank | 호스트가 제공한 후보·직무·기술 어휘의 배치 랭킹 |
| Native Progress Projection | 수치 목표·준비 상태·AC 완료율·근거 웨이포인트 집계 |
| Native Owned I/O | 파일 소유권·제한 읽기·상태 게시·원장 회전/추가 및 OS 잠금 |
| Native JSON & Provider Policy | 엄격한 JSON·레거시 정규 바이트·원장 재생·공급자 예약 및 사용량 검증 |
| Native Provider Response & Attempts | 모델·함수 호출·산출물 범위·Batch 자문·비용 및 실행 시도 검증 |
| Native SSE & Round Receipts | 증분 SSE 프레임·운영 요약·회차별 사용량 및 비용 배치 |
| Native HTTP/SSE Transport | 고정 주소·TLS 검증·Responses/Batch·증분 스트리밍·리다이렉트 차단 |
| Native Windows Process | 선택 빌드·중단 상태 생성·Job 편입·부모 식별·종료 확인 |

## 설치

공개 v0.22.0 소스 트리에서 Python 구현·연결부·테스트·예제·패키징 설정을 제거했다. Cargo, Rust 1.89 이상(전체 크레이트 기준), 네이티브 의존성 빌드용 플랫폼 C 도구 체인을 사용한다. OpenSSL CLI는 임시 TLS 인증서 테스트에만 필요하며 실행 시 인터프리터는 필요하지 않다.

~~~sh
cargo build --release --locked --manifest-path native/ballistic/Cargo.toml
cargo build --release --locked --manifest-path native/evidence/Cargo.toml
cargo build --release --locked --manifest-path native/transport/Cargo.toml
cargo build --release --locked --manifest-path native/process/Cargo.toml
~~~

전체 크레이트를 반복 빌드할 때는 저장소 루트에서 각 명령에 `--target-dir target`을 선택적으로 추가한다. Cargo가 Evidence와 Transport의 호환되는 공통 의존성 빌드 산출물을 재사용할 수 있다. 기능 플래그나 lockfile 해석이 다르면 재컴파일될 수 있으며 실행 파일과 라이브러리는 `target/release`에서 확인한다. 기본 개별 target 경로, lockfile 및 오프라인·네트워크 경계는 유지한다.

### 네이티브 CLI

저장소 루트에서 실행 파일을 호출한다(Windows는 .exe 추가). 기존 콘솔 명령을 대체하며 JSON stdin 계약은 유지한다. DB 상위 디렉터리를 먼저 생성한다.

~~~sh
native/evidence/target/release/boiled-evidence --help
native/evidence/target/release/boiled-evidence rag build --db local-output/index.sqlite3 --root skills --source skills/ballistic/SKILL.md
native/evidence/target/release/boiled-evidence rag search --db local-output/index.sqlite3 --root skills --query "Ballistic execution"
native/evidence/target/release/boiled-evidence rag verify --db local-output/index.sqlite3 --root skills
native/evidence/target/release/boiled-evidence qa counts --report report.xml --format junit
native/evidence/target/release/boiled-evidence artifact --run local-run --relative result.bin
native/evidence/target/release/boiled-evidence fixture --out local-fixture
native/evidence/target/release/boiled-evidence compare --suite local-fixture/suite.json --suite-sha256 EXPECTED_SHA256
~~~

비교용 SHA-256은 신뢰할 수 있는 별도 영수증에서 얻는다. 예제는 로컬 합성 평가이며 모델 호출은 없다.

고정된 SHA-256을 이용한 QA 평가와 원본 바이트 산출물 추출은 [네이티브 CLI 명령](native/evidence/README.md#named-native-commands-v0220)을 참고한다. 단순 테스트 수 집계는 수용 증거가 아니며, 고정된 평가 결과의 실패 항목을 확인해야 한다.

### 네이티브 계약과 검증

- [Ballistic](native/ballistic/README.md): DAG 시간 구간, 관측 재생, 스케줄링, 잔여 용량, 예측 보정.
- [Evidence](native/evidence/README.md): 의존성 검증, 증거 영수증, QA, 원장, 공급자 정책, SQLite 검색.
- [Transport](native/transport/README.md): 소유권 기반 스트리밍, 제한 HTTP 경로 및 TLS 권한 경계.
- [Process](native/process/README.md): Windows 소유 Job 수명 관리. 다른 플랫폼은 지원하지 않는 요청을 거부한다.

~~~sh
cargo test --release --locked --manifest-path native/ballistic/Cargo.toml
cargo test --release --locked --manifest-path native/evidence/Cargo.toml
cargo test --release --locked --manifest-path native/transport/Cargo.toml
cargo test --release --locked --manifest-path native/process/Cargo.toml
~~~

네이티브 CPU 실측 예제(LLM 비교 아님):

~~~sh
cargo run --release --locked --manifest-path native/ballistic/Cargo.toml --example workload
cargo run --release --locked --manifest-path native/ballistic/Cargo.toml --example workload -- --ranked
~~~

[이관 검증](docs/native-v0220-verification.md)을 참고한다. Python import API 및 콘솔 스크립트 제거는 의도적인 호환성 변경이다. 이전 구현과 실측은 [v0.21.0 태그](https://github.com/hoony5/boiled-agent-flow/tree/v0.21.0)에 보존한다. 비공개 호스트는 이번 이관 범위가 아니다.

## 라이선스

[MIT](LICENSE) · BOILED (보일드) / hoony5. 제3자 권리는 별도로 적용된다.

## 네이티브 실행 계약

[Runtime Contracts 스킬](skills/runtime-contracts/SKILL.md) · [이관 검증 및 실측](docs/runtime-rust-migration.md). 원장 기록, 잠금, 권한 및 최종 합격 판정은 기존 호스트에 남아 있다.

## 네이티브 랭킹 및 진행 상태

[네이티브 API](native/evidence/README.md) · [이관 검증 및 실측](docs/projection-rust-migration.md). 내부 직무별 스킬 정책 및 실제 작업 권한은 호스트에 남아 있다.

## 네이티브 원장 저장 및 잠금

[API](native/evidence/README.md) · [이관 검증 및 실측](docs/io-rust-migration.md). 원본 권한 및 전체 트랜잭션의 잠금 수명과 복구는 호스트가 책임진다.

## 네이티브 JSON 및 공급자 정책

[API](native/evidence/README.md) · [이관 검증 및 실측](docs/json-policy-rust-migration.md). 공급자 호출이나 실행권을 부여하지 않는다.

## 네이티브 공급자 응답 및 실행 시도

[API](native/evidence/README.md) · [이관 검증 및 실측](docs/provider-rust-migration.md). 모델 호출과 요율표·원장 기록 및 승인 권한은 호스트에 남아 있다.

## 네이티브 SSE와 회차별 영수증

[API](native/evidence/README.md) · [이관 검증 및 실측](docs/sse-round-rust-migration.md). HTTP 전송과 자격 증명·실행 권한은 기존 호스트에 남아 있다.

## 네이티브 HTTP/SSE 전송

[전송 API 및 신뢰 경계](native/transport/README.md) · [실측 및 검증](docs/http-rust-migration.md). 로컬 시험은 실제 키나 모델 호출을 사용하지 않는다. Batch 등 다른 전송 경로는 아직 호스트에 남아 있다.

## 네이티브 스트리밍 공급자 경로 (v0.15.0)

Batch 업로드·생성·조회·취소·다운로드 및 저장 응답 조회가 고정 주소 네이티브 HTTP 스트리밍 핸들을 사용한다. 기존 호스트의 조기 응답 ID 관측과 GET 전용 복구, 파일 크기 제한, 비용·승인 정책을 보존한다. [전송 계약](native/transport/README.md) · [검증 결과](docs/http-stream-rust-migration.md).

## 추가 네이티브 Responses 경로 (v0.16.0)

입력 토큰 계산과 계약·리뷰·빌드·공유 메모리·5계층 진단 요청의 HTTP 전송을 기존 Rust 모듈로 통합했다. 요청 검증·비용·권한·응답 판정은 호스트에 유지한다. 당시 관리자 청구 조회와 온라인 인증은 별도 신뢰 경계 검증을 위해 이관에서 제외했다. [검증](docs/remaining-http-rust-migration.md).

## 네이티브 관리자 조회·세션 전송 및 작업 편성 (v0.17.0)

조직 비용과 프로젝트 조회는 고정 API 주소의 GET 전용 진입점으로, AuthServer는 호스트가 제공하는 정확한 URL 핀과 HTTPS를 검증하는 별도 진입점으로 분리한다. 합성 루프백 HTTP는 명시적 허용과 포트가 필요하다. 실제 세션 권한 판정 및 Decimal 청구 집계는 기존 호스트에 남아 있으며 고객 청구 승인이나 작업 수용을 증명하지 않는다. 위임의 내부·외부 의존성 및 유예 검증 단계의 의존성 제약을 Rust에서 확인한다. [검증](docs/authority-schedule-rust-migration.md).

## 네이티브 작업 배정 및 워커 관측 (v0.18.0)

DAG의 고유 후속 노드 수를 역위상 순서에서 비트셋으로 집계하고 기존 우선순위와 ID 정렬 규칙을 보존한다. 비트셋 작업 집합이 32 MiB를 초과하면 동일 결과의 희소 탐색으로 전환한다. 현재 실행 중 작업과 가용 슬롯을 계산하며 소유자 미확인 작업도 점유로 처리한다. 모델 재시도 및 승격은 호스트가 제공한 기존 카탈로그와 실패 원인·검증 사실을 사용한다. 워커 로그는 원본 바이트로 전달하여 해시·오류·토큰 사용량을 계산하고 원문은 영수증에 포함하지 않는다. 실제 프로세스 생성·중단·트리 소유권과 최종 수용은 호스트가 책임진다. [검증 및 실측](docs/orchestration-rust-migration.md).

## 네이티브 Windows 프로세스 수명 관리 (v0.19.0)

일반 EXE는 Windows CreateProcessW의 중단 상태 및 생성 시점 Job 편입을 이용해 시작한다. Relay는 기존 권한·비용 예약·원장 arm 기록이 성공한 뒤에만 실행을 재개한다. 부모와 자식의 실제 OS 핸들로 종료를 관측하며, Job 종료 후 활성 프로세스 수가 0인지 확인한다. BAT/CMD는 기존 Python 게이트를 유지하지만 외부 프로세스는 동일한 Job 안에서 실행한다. POSIX, 일반 워커 Popen 및 전체 오케스트레이터는 아직 호스트에 남아 있다. Job은 샌드박스나 고객 권한 증명이 아니다. [실측 및 검증](docs/process-rust-migration.md).

## 네이티브 일반 워커 수명 관리 (v0.20.0)

관리형 fixture 워커와 Provider fixture 실행은 중단 상태 Job 생성, 호스트가 제한한 명시적 환경 및 stdin 파이프, 검증된 종료를 제공하는 Rust 프로세스 라이브러리를 사용한다. 프로세스 ABI가 2로 변경되었으므로 이전 DLL을 재사용하지 말고 다시 빌드해야 한다. 실제 종료 시 Job 활성 멤버 0과 루트·종료 직전 확보한 멤버 핸들의 종료 신호를 확인한다. 일반적인 Popen 전체 대체나 POSIX 이관, 실제 모델 CLI 실행 허용은 범위 밖이다. [검증 및 실측](docs/native-worker-rust-migration.md).
