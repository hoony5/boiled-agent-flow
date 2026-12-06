"""Evidence-only multi-dimensional labels for immutable source chunks.

Labels are lexical search hints, never proof that a skill grants a capability.
"""
from __future__ import annotations

import re

VERSION = "agent-flow-skill-facets.v1"

TERMS = {
    "function": r"기능|동작|implement|feature|capabilit|behavio[u]?r",
    "intent": r"목적|목표|문제|해결|goal|problem|purpose|when to use|use case",
    "structure": r"구조|구성|architecture|module|component|folder|hierarch|diagram",
    "procedure": r"절차|순서|단계|흐름|workflow|procedure|step\s*\d|checklist|first,",
    "example": r"사례|예제|예시|example|scenario|sample|for instance|case study",
    "precondition": r"사전|필수조건|전제|prerequisit|before you|requires?|setup",
    "constraint": r"제약|금지|주의|한계|제외|must not|do not|never|limit|constraint",
    "input_output": r"입력|출력|인수|결과물|\binput\b|\boutput\b|returns?|payload|schema",
    "dependency": r"의존|종속|depends? on|dependency|dependencies|upstream|import ",
    "verification": r"검증|테스트|수용|확인|test|assert|verify|validation|acceptance",
    "failure_recovery": r"오류|실패|복구|재시도|exception|failure|retry|rollback|recovery",
    "security_permission": r"보안|권한|비밀|secret|security|permission|credential|auth",
    "performance": r"성능|최적화|지연|메모리|performance|latency|profil|cache|\bgc\b",
    "compatibility": r"호환|버전|플랫폼|환경|compatib|platform|version|windows|linux|macos",
    "data_flow": r"데이터|저장|변환|상태|data flow|data model|storage|state|transform",
    "lifecycle": r"생명주기|수명|시작|종료|lifecycle|initialize|dispose|startup|shutdown",
    "anti_pattern": r"안티패턴|피해야|피할것|anti.pattern|pitfalls?|avoid|common mistake",
    "tool_command": r"명령|스크립트|도구|\bcli\b|command|terminal|script",
    "decision_tradeoff": r"판단|대안|트레이드오프|선택|trade.off|decision|alternative|option",
    "integration": r"연동|통합|integration|connect|api|webhook|adapter",
    "observability": r"관찰|추적|로깅|모니터링|logging|observab|metrics|trace",
    "resource_cost": r"비용|예산|토큰|리소스|budget|cost|tokens?|quota|memory usage",
}

PATTERNS = {key: re.compile(value, re.IGNORECASE)
            for key, value in TERMS.items()}


def classify(content, *, start_char=0):
    return {name: _evidence(pattern, content, start_char)
            for name, pattern in PATTERNS.items()
            if pattern.search(content)}


def _evidence(pattern, content, offset):
    hits = []
    for match in pattern.finditer(content):
        hits.append({"text": match.group(), "start_char": offset + match.start(),
                     "end_char": offset + match.end()})
        if len(hits) == 3:
            break
    return hits


def dimensions():
    return tuple(TERMS)
