<div align="center">

<img src="media/friends.ko.svg" width="600" alt="먼지 친구 몽글, 폴폴, 두리">

# Dendra

**회사가 정한 것을 AI가 기억하고, 그대로 일합니다.**

[![Release](https://img.shields.io/github/v/release/FraxGen-Dev/dendra?label=release)](https://github.com/FraxGen-Dev/dendra/releases/latest) [![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) [![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)](#설치)

[English](README.md) | **한국어** | [日本語](README.ja.md) | [简体中文](README.zh-CN.md)

</div>

<img src="media/home.ko.png" alt="Dendra 첫 화면: 인사, 봐야 할 카드, 작은 먼지 친구 셋">

AI에게 회사 일을 맡기면 매번 처음부터 설명하게 됩니다. 환불은 며칠까지인지, 지난번 할인 행사는 왜 접었는지, 이 고객에게는 어떤 말투로 쓰는지. 누군가 한 번 알려 줬어도 그 사람의 대화 안에만 남습니다.

Dendra는 그것을 회사가 갖게 합니다. 가격, 규칙, 정한 것, 해 본 일이 회사 저장소 한곳에 쌓이고, 누가 어떤 일을 시키든 AI는 거기서 필요한 줄을 찾아 읽고 시작합니다. 작은 팀과, 혼자 회사를 키우는 개발자를 위해 만들었습니다.

## 설치

**Windows 10, 11.** PowerShell에 붙여 넣으세요. 관리자 권한은 필요 없습니다.

```powershell
irm https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.ps1 | iex
```

**Linux** (x86-64, Ubuntu 22.04 이상)

```sh
curl -fsSL https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.sh | sh
~/.local/bin/dndr
```

브라우저가 열리고 첫 질문이 나옵니다. 답하고 나면 할 일을 한 줄 적으면 됩니다.

일은 내 PC의 [Claude Code](https://code.claude.com/)가 합니다. Claude 유료 요금제나 API 키가 필요하고, Dendra는 무료입니다. [Codex](https://github.com/openai/codex)가 있으면 함께 쓸 수 있습니다. 회사 지식은 [git](https://git-scm.com/)에 담깁니다. Windows에서는 없는 프로그램을 첫 화면에서 바로 설치할 수 있습니다.

<details>
<summary>파일로 받기, "Windows의 PC 보호" 창</summary>

[dendra-windows-x86_64.zip](https://github.com/FraxGen-Dev/dendra/releases/latest/download/dendra-windows-x86_64.zip)을 받아 압축을 풀고 `dendra.exe`를 두 번 누르세요. 옆의 `dndr.exe`가 본체이니 두 파일을 같은 폴더에 두세요. 설치 과정이 없어서, 지울 때는 폴더만 지우면 됩니다. 회사 지식과 기록은 그대로 남습니다.

파란 "PC 보호" 창이 뜨면 **추가 정보**, **실행**을 차례로 누르세요. 돈을 내고 받는 서명 인증서가 아직 없어서 나오는 창입니다. 파일은 이 소스로 GitHub에서 만들고, 체크섬은 [SHA256SUMS](https://github.com/FraxGen-Dev/dendra/releases/latest/download/SHA256SUMS)에 있습니다.

</details>

## 이렇게 씁니다

예약 앱을 만드는 작은 팀의 네 장면입니다.

### 한 번 말하면 회사 규칙이 됩니다

"앞으로는…" 하고 말한 뒤 **넣기**를 누르세요. 다음에 다른 역할에게 다른 일을 맡겨도 그 규칙을 지킵니다.

<img src="media/gif/ko-1-rule.gif" width="100%" alt="앞으로 지켜 달라고 한 말이 회사 규칙이 되고, 나중에 다른 역할이 한 일도 그 규칙을 지킨다">

### 한 곳을 고치면 이어진 곳도 바뀝니다

요금을 바꾸면 그 요금이 적힌 다른 곳을 찾아 옛 글과 새 글을 나란히 보여 줍니다. 한 번 눌러 모두 바꿉니다.

<img src="media/gif/ko-2-connected.gif" width="100%" alt="수첩에서 요금을 바꾸면 이어진 세 곳이 나오고, 한 번 눌러 모두 바꾼 뒤 다음 답이 새 요금을 쓴다">

### 목표 한 줄이 팀 전체로 내려갑니다

개발, 디자인, 마케팅은 하는 일이 달라도 회사의 규칙과 목표를 함께 물려받습니다. 목표가 바뀌면 팀장이 자기 팀의 일을 고치고, 바뀐 것은 한곳에 남습니다.

<img src="media/gif/ko-3-team.gif" width="100%" alt="목표 한 줄이 두리에서 개발 팀장으로, 다시 화면 담당으로 내려가고 바뀐 내용이 한곳에 남는다">

### 만드는 사람과 확인하는 사람이 다릅니다

한 줄로 부탁하면 일을 나누고 순서를 정합니다. 만들지 않은 쪽이 확인하고, 모자라면 돌려보냅니다. 마지막 "끝"은 사람이 누릅니다.

<img src="media/gif/ko-4-split.gif" width="100%" alt="한 줄 부탁이 만들기와 확인 차례로 나뉘어 돌아가고, 완성된 소개 웹 페이지를 연다">

<sub>실제 화면이고 에이전트의 답은 손대지 않았습니다. Claude Sonnet으로 찍었고, 사람 역할은 AI 에이전트가 맡았습니다. 기다리는 시간과 다시 누른 장면은 잘라 냈고, 사용량 숫자는 가렸습니다.</sub>

## 쌓는 것만큼, 꺼내 쓰는 것

지식이 천 줄, 만 줄로 늘면 통째로 읽힐 수 없습니다. Dendra는 부탁을 읽고 지금 일에 필요한 줄만 골라 실어 줍니다.

- **말이 달라도 찾습니다.** "돈 언제까지 돌려줘?"라고 물어도 "환불 기한"을 찾아냅니다. 뜻을 견주는 표가 프로그램 안에 들어 있어서, 찾는 동안 모델을 부르지도 인터넷에 묻지도 않습니다. 지금은 한국어와 영어로 됩니다.
- **어긋나면 먼저 말합니다.** 부탁이 회사가 정한 것과 다르면 알려 줍니다. 돈, 손님에게 나가는 글, 안전이 걸린 일은 만들기 전에 묻도록 했습니다.
- **낡은 값을 걸러 냅니다.** 값이 바뀌면 옛 줄 대신 지금 줄을 쓰고, 두 줄이 서로 다르면 어느 쪽이 맞는지 묻습니다.
- **무엇을 썼는지 보여 줍니다.** 답 아래의 "회사 지식 4가지를 썼습니다"를 누르면 누가 언제 적은 것인지 나옵니다.

모든 지식은 git에 든 글이라 직접 읽고 고칠 수 있습니다. 새로 들어가는 규칙과 값은 사람이 승인합니다.

## 만든 것

"지금 화면은 시제품 같아서 남한테 못 보여 줘." 이 한마디에 디자인 담당이 시안 세 개를 그려 왔습니다. 하나를 고르자 그림을 뽑고, 개발 담당이 게임에 입히고, 테스트 담당이 한 판을 깨 본 뒤 한 번 돌려보냈습니다.

<p align="center">
<img src="media/game-1.jpg" width="24%" alt="먼지 밀기 제목 화면, 털이 북슬북슬한 먼지들과 시작 단추">
<img src="media/game-2.jpg" width="24%" alt="레벨 24, 판 위에 먼지 여덟과 솔 두 개">
<img src="media/game-3.jpg" width="24%" alt="판을 깬 화면, 별 세 개와 쓰레받기에 담긴 먼지">
<img src="media/game-4.jpg" width="24%" alt="레벨 목록, 털실로 이어진 먼지들">
</p>

<sub>Claude Opus 5.6이 만들었고 시안은 사람이 골랐습니다. 나머지 지시는 AI 에이전트가 맡았습니다. API 요금으로 치면 약 23달러입니다.</sub>

## 먼지 친구 셋

| | 맡은 일 | 가끔 하는 일 |
|---|---|---|
| **몽글** | 부탁을 받고, 초안을 쓰고, 정할 것을 모아 보고합니다 | 꾸벅 인사하기 |
| **폴폴** | 회사 지식을 정리하고 낡은 것을 찾아냅니다 | 먼지떨이에 재채기하기 |
| **두리** | 우리 회사에 필요한 역할을 뽑고 팀장을 챙깁니다 | 망원경으로 좋은 사람 찾기 |

화면 구석에서 놀 때는 모델을 부르지 않으니 비용이 들지 않습니다. 설정에서 쉬게 할 수도 있습니다.

## 다른 도구와 비교

같은 Windows PC에서 같은 카페 업무를, 이름을 가린 두 도구에도 시켜 봤습니다. A사는 AI 에이전트 관리 프로그램, B사는 코딩 에이전트용 작업 보드입니다.

| | Dendra | A사 | B사 |
|---|---|---|---|
| 대기 중 메모리 | **약 30MB** | 약 1.5GB | 약 260MB |
| 디스크 | **약 37MB** | 약 5.0GB | 약 0.7GB |
| 처음 실행부터 첫 결과까지 | **약 3분** | 약 13분 30초 | 약 3분 |
| 에이전트 권한 | **역할마다 정한 만큼만** | "모두 건너뛰기"가 기본 | "모두 건너뛰기"가 기본 |
| 한 번 말한 규칙을 다음 일에서 | **지킴** | 못 지킴 | 지킴(승인 2번, 병합 3번 뒤) |

<details>
<summary>어떻게 쟀나</summary>

<sub>세 도구를 2026-12-21에 같은 모델(Claude Sonnet)과 같은 요청으로 한 번씩 쟀고, Dendra의 메모리와 프로그램 크기는 2026-12-26에 이번 판으로 다시 쟀습니다. 그 뒤 A사와 B사가 달라졌을 수 있습니다. 메모리는 에이전트를 뺀 프로그램의 값입니다. A사와 B사의 디스크에는 데이터와 설치 때 생긴 캐시가 들어 있고, B사의 약 0.5GB는 따로 내려받는 Claude Code입니다. 시간은 처음 실행부터 첫 답까지이고, A사는 설치 3분과 Windows 초기 설정이 막혀 우회한 시간, B사는 첫 다운로드와 설정 약 1분이 들어 있습니다. Dendra는 실행 파일을 미리 받아 두었습니다. 표에는 Dendra가 돋보인 항목을 담았습니다. 같은 세 가지 일에 Dendra 0.2.1은 클릭 15번과 약 $0.41, B사는 14번과 약 $0.15가 들었습니다.</sub>

</details>

## 알아 두세요

- **내 PC에서 돕니다.** 회원 가입, Dendra 서버, 사용 추적이 없습니다. 맡긴 일에 필요한 글은 내가 쓰는 Claude나 Codex로 갑니다.
- **비용은 내 요금제에서 나갑니다.** Claude가 한 일은 카드마다 얼마가 들었는지 보입니다.
- **혼자 돌지 않습니다.** 구독으로 쓸 때 예약한 일은 준비만 해 두고, 사람이 시작을 눌러야 돌아갑니다.
- **팀과 함께 쓸 수 있습니다.** 비공개 GitHub나 GitLab 저장소를 이으면 모두가 같은 작업판과 지식을 봅니다.
- 화면은 한국어와 영어로 나옵니다. 메모리는 8GB를 권합니다.

명령, 구조, 권한이 돌아가는 방법은 [안내서](GUIDE.ko.md)에 있습니다. 이 저장소를 살펴보는 AI 에이전트도 거기서 시작하세요.

## 라이선스

[MIT](LICENSE), Copyright (c) 2026 FraxGen Inc. 함께 들어간 글꼴, 라이브러리, 뜻 표의 라이선스는 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)에 있습니다.

[INGKM](https://ingkm.com)과 [한장](https://github.com/PavlovKim/hanjang)을 만든 FraxGen Inc.가 만듭니다. 이름은 신경세포가 신호를 받아들이는 가지돌기(dendrite)에서 왔습니다. Claude는 Anthropic, Codex는 OpenAI의 제품이고, Dendra는 두 회사와 관계없는 독립 프로젝트입니다.
