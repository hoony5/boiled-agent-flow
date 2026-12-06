# BOILED Agent Flow

[English](README.md) · [아키텍처](ARCHITECTURE.ko.md) · [Architecture](ARCHITECTURE.md)

**하나의 에이전트와 다수의 에이전트가 수행하는 일의 본질은 같다. 차이는 실행 방식에 있다.**

에이전트 수는 능력의 척도가 아니다. 동등한 모델 역량·도구·권한·정보 접근과 충분한 실행 자원이 주어진다면, 다수의 에이전트가 분담하는 분해 가능한 작업을 단일 에이전트도 순차적으로 수행할 수 있다는 전제에서 출발한다. 역할은 책임의 구분이지 반드시 별도의 실행 인스턴스를 뜻하지 않는다.

기본은 단일 에이전트다. 병렬 실행, 컨텍스트 격리, 전문 자원 및 실제 독립 검토의 편익이 조율·통합 비용보다 클 때만 확장한다. 실행 수와 무관하게 작업 의존성, 합격 기준, 증거 요구사항 및 권한 경계를 유지한다. 독립 검증을 작업자의 자기평가로 대체하지 않는다.

이는 명시된 조건에서의 설계 가설이며 임의의 에이전트와 워크로드에서 품질·시간·비용·신뢰성이 같다는 실증 주장이 아니다. 동일 조건의 실제 측정으로 실행 구조를 결정한다.

## 공개 범위 (v0.1.0)

기존 Agent Flow에서 독립적으로 분리한 공급자 중립 오프라인 기반이다. 전체 오케스트레이션 셸, 모델 런타임, 자율 코딩 에이전트가 아니며 모델 호출·작업자 명령 실행·훅 설치를 수행하지 않는다.

| 구성 | 책임 |
|---|---|
| `agent_flow_core.dependency_graph` | 작업 ID, 의존성 참조와 순환 여부 검증 |
| `agent_flow_core.queue_relay_fencing` | 협력적 단일 호스트의 세대 및 오래된 실행권 검사. 원자적 할당과 인증은 호스트 책임 |
| `agent_flow_core.run_artifact` | 제한된 파일 읽기, 바이트 수 및 SHA-256 영수증 |
| `agent_flow_core.local_declarative_qa` | 별도로 관리하는 고정 합격 기준과 실제 파일 비교 |
| `agent_flow_core.local_test_report_qa` | SHA 고정 JUnit/TRX 및 정확한 합격 사례 ID 검사 |
| `agent_flow_core.local_paired_scorecard` | 대응 실험의 합격 결과·지연·보고된 사용량 및 비용 비교. 미확인 값을 0으로 처리하지 않음 |
| `evidence_rag` | SQLite FTS5 기반 원본 문서 검색 및 바이트·줄·해시 근거 확인 |

## 설치

Python 3.11 이상. Evidence RAG에는 FTS5를 지원하는 Python SQLite가 필요하다. 외부 런타임 패키지 및 API 키는 필요 없다. GitHub에서 로컬로 설치하며 패키지 레지스트리 게시를 의미하지 않는다.

```sh
git clone https://github.com/hoony5/boiled-agent-flow.git
cd boiled-agent-flow
python -m pip install .
```

## 재현 가능한 비교 예제

```sh
agent-flow-fixture --out local-output
```

신규 디렉터리에 합성 입력·산출물·평가 기준·JUnit 보고서를 생성하고 대응 실험 4쌍을 평가한다. 모델 호출은 없다. 기존 `direct`, `agent_flow` 이름은 비교군 식별자이지 에이전트 수가 아니다. 단일·다중 에이전트 비교는 두 전략을 동일 조건에서 실제 실행한 뒤 증거를 입력해야 한다. 예제의 결과는 합성 자료이며 실제 성능 수치가 아니다.

```sh
agent-flow-compare --suite local-output/suite.json --suite-sha256 <sha256>
```

SHA는 변경 후 다시 계산한 값이 아니라 사전에 고정한 명세의 해시를 사용한다. [평가 계약](docs/EVALUATION.md)을 참고한다.

## 작업 의존성 검증

```python
from agent_flow_core.dependency_graph import validate_dependencies

validate_dependencies({
    "plan": {"depends_on": []},
    "implement": {"depends_on": ["plan"]},
    "verify": {"depends_on": ["implement"]},
})
```

## 근거 검색

```python
from pathlib import Path
from evidence_rag import EvidenceIndex, sha

docs = Path("docs").resolve()
source = docs / "EVALUATION.md"
index = EvidenceIndex("local-index.sqlite3", allowed_roots=[docs])
index.rebuild([{
    "name": "evaluation",
    "path": str(source),
    "sha256": sha(source.read_bytes()),
}])
for hit in index.search("evidence verification", budget_bytes=8000)["hits"]:
    print(hit["source_path"], hit["start_line"], hit["content_sha256"])
```

검색 결과는 모델이 생성한 답변이 아니라 원본에서 조회한 근거다. 활용 전에 호스트의 접근 권한을 적용해야 한다. 검색 인덱스는 재생성 가능한 파생 데이터이며 DB 파일이나 비공개 코퍼스는 배포하지 않는다.

## 검증

```sh
python -B -m unittest discover -s tests -v
```

[보안 경계](SECURITY.md). 로컬 테스트 및 합성 비교 결과는 실모델 E2E 동등성이나 독립적인 제품 합격 판정을 입증하지 않는다.

## 라이선스

[MIT](LICENSE) · BOILED (보일드) / hoony5. 제3자 권리는 별도로 적용된다.
