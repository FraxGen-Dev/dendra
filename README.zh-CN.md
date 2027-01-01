<div align="center">

<img src="media/friends.svg" width="600" alt="灰尘伙伴 Pip、Dusty 和 Tuft">

# Dendra

**公司定下的事，AI 记得住，也照着做。**

[![Release](https://img.shields.io/github/v/release/FraxGen-Dev/dendra?label=release)](https://github.com/FraxGen-Dev/dendra/releases/latest) [![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) [![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)](#安装)

[English](README.md) | [한국어](README.ko.md) | [日本語](README.ja.md) | **简体中文**

**目前还是预览版。在 1.0 之前，功能可能会变，也可能出问题。**

</div>

<img src="media/home.png" alt="Dendra 首页：问候、需要你看的卡片，还有三个小灰尘伙伴">

把公司的事交给 AI，每次都得从头讲起：几天之内可以退款，上次的打折活动为什么停了，给这位客户写东西该用什么语气。就算有人教过一次，也只留在那个人的对话里。

Dendra 让这些东西归公司所有。价格、规则、定下的事、试过的事，都积累在公司的同一个仓库里。不管谁交代什么工作，AI 都会先从里面找出需要的那几行，读完再开始。它是为小团队和独自把公司做大的开发者做的。

## 安装

**Windows 10、11。** 粘贴到 PowerShell 里即可，不需要管理员权限。

```powershell
irm https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.ps1 | iex
```

**Linux**（x86-64，Ubuntu 22.04 及以上）

```sh
curl -fsSL https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.sh | sh
~/.local/bin/dndr
```

浏览器会打开，出现第一个问题。回答完，用一行字写下要做的事就行。

干活的是你电脑上的 [Claude Code](https://code.claude.com/)。需要 Claude 付费套餐或 API 密钥，Dendra 本身免费。有 [Codex](https://github.com/openai/codex) 的话可以一起用。公司知识保存在 [git](https://git-scm.com/) 里。在 Windows 上，缺少的程序可以直接在第一个画面里安装。

<details>
<summary>下载文件使用，以及“Windows 已保护你的电脑”窗口</summary>

下载 [dendra-windows-x86_64.zip](https://github.com/FraxGen-Dev/dendra/releases/latest/download/dendra-windows-x86_64.zip)，解压后双击 `dendra.exe`。旁边的 `dndr.exe` 才是本体，两个文件要放在同一个文件夹里。它不需要安装，想删掉时删除文件夹就行。公司知识和记录会原样保留。

如果弹出蓝色的“已保护你的电脑”窗口，依次点**更多信息**、**仍要运行**。出现这个窗口，是因为我们还没有付费的签名证书。文件由 GitHub 用这里的源码构建，校验和在 [SHA256SUMS](https://github.com/FraxGen-Dev/dendra/releases/latest/download/SHA256SUMS) 里。

</details>

## 从手头的文档开始

不必从白纸开始。首次设置完成后就能看到“Fill from your documents”（之后在**公司手册**里），把平时用的说明、价目表、操作方法放进去，Dendra 会挑出公司该记住的内容，并附上原句作为依据。只有你选中的才会写入。

- **与已知内容不同时并排显示。** 比如“现在是 15 分钟，文档写 10 分钟”，你可以对照原来的一行和改后的一行再决定。如果新值从下个月才开始，在那之前要用的现值也会保留。
- **看起来像密码的行会被去掉。** 上传的原文件也不会保留。
- 可以读取文本、表格(csv)、网页和 Word 文件，开始前会显示预计费用。需要 Claude Code。

## 这样用

下面是一个做预约应用的小团队的四个场景。

### 说一次，就成了公司规则

说一句“以后……”，再点 **Add**。下次把别的工作交给别的角色，它也会遵守这条规则。

<img src="media/gif/en-1-rule.gif" width="100%" alt="要求以后照做的一句话成了公司规则，之后另一个角色做的工作也遵守它">

### 改一处，提醒你还要看哪里

改了价格，AI 会通读公司文档，连换了说法的行也一起找出来，把旧文和新文并排给你看。选好的行点一下就改好。有时也会漏掉，重要的地方请自己再看一遍。

<img src="media/gif/en-2-connected.gif" width="100%" alt="在手册里改价格后列出三处相关内容，点一下全部改好，下一个回答用的是新价格">

### 一行目标，传到整个团队

开发、设计、营销做的事不同，但都一起继承公司的规则和目标。目标一变，负责人就调整自己团队的工作，改了什么都留在一处。

<img src="media/gif/en-3-team.gif" width="100%" alt="一行目标从 Tuft 传到开发负责人，再传到界面开发，改动内容留在一处">

### 做的人和检查的人不是同一个

用一行字提出请求，它会分好工、排好顺序。由没参与制作的一方来检查，不合格就退回去。最后的“Finish”由人来按。

<img src="media/gif/en-4-split.gif" width="100%" alt="一行请求分成制作和检查两步依次进行，最后打开做好的网页">

<sub>画面是真实的，智能体的回答没有改动。使用 Claude Sonnet 拍摄，由 AI 智能体扮演使用者。等待时间和重新点击的片段已剪掉，用量数字已遮住。</sub>

## 攒得下，也要取得出

知识多到上千行、上万行时，不可能整个读一遍。Dendra 会读懂你的请求，只挑出眼下这件工作需要的几行交给 AI。

- **说法不同也找得到。** 用英语问“When can a customer get their money back?”，它也能找出“Refund period”。比较词义用的表就在程序里，查找时不调用模型，也不联网查询。目前支持英语和韩语。
- **有出入会先告诉你。** 请求和公司定下的事不一致时，它会提醒你。涉及钱、发给客人的文字、安全的事，会让 AI 动手之前先问。
- **消息会传开。** 在一个对话里说过“款到了”“截止日期推迟了”，在别的对话里问也能答上来。
- **要发出去的文字会再看一遍。** 答案里有要发给客人或合作方的文字时，会另外和公司文档对照，指出不一致的地方，点一下就能改。也会有漏掉的，重要的文字请自己再读一遍。可以关掉。
- **过时的值会筛掉。** 值变了就用现在这一行，不用旧的；两行对不上时，会问你哪一行才对。
- **用了什么，看得见。** 点开答案下方的“用到了 4 条公司知识”（英语界面是 **Company knowledge used: 4**），就能看到是谁在什么时候写的。

所有知识都是 git 里的文字，可以自己读、自己改。新增的规则和值要经人批准。

## 做出来的东西

“现在的画面像个样品，没法给别人看。”就这一句话，设计成员画来了三套方案。选定一套后，制作图片，开发成员把它装进游戏，测试成员通了一关，然后退回了一次。

<p align="center">
<img src="media/game-1.jpg" width="24%" alt="Push the Dust 的标题画面，毛茸茸的灰尘们和开始按钮">
<img src="media/game-2.jpg" width="24%" alt="第 24 关，棋盘上有八个灰尘和两把刷子">
<img src="media/game-3.jpg" width="24%" alt="过关画面，三颗星和装进簸箕的灰尘">
<img src="media/game-4.jpg" width="24%" alt="关卡列表，用毛线连起来的灰尘们">
</p>

<sub>由 Claude Opus 5.6 制作，方案由人挑选，其余指示由 AI 智能体给出。按 API 价格计算约 23 美元。</sub>

## 三个灰尘伙伴

| | 负责的事 | 偶尔会做的事 |
|---|---|---|
| **Pip** | 接下请求、写草稿，把要拍板的事汇总起来汇报 | 点头鞠个躬 |
| **Dusty** | 整理公司知识，找出过时的内容 | 被掸子呛得打喷嚏 |
| **Tuft** | 挑选公司需要的角色，照应负责人 | 举着望远镜找好人才 |

它们在屏幕角落玩耍时不调用模型，所以不花钱。也可以在设置里让它们休息。

## 和其他工具的比较

在同一台 Windows 电脑上，我们把同样的咖啡馆工作也交给了另外两个隐去名字的工具。A 公司是 AI 智能体管理程序，B 公司是面向编程智能体的任务看板。

| | Dendra | A 公司 | B 公司 |
|---|---|---|---|
| 空闲时内存 | **约 30MB** | 约 1.5GB | 约 260MB |
| 磁盘 | **约 37MB** | 约 5.0GB | 约 0.7GB |
| 从首次运行到第一个结果 | **约 3 分钟** | 约 13 分 30 秒 | 约 3 分钟 |
| 智能体权限 | **只给每个角色规定的部分** | 默认“全部跳过” | 默认“全部跳过” |
| 说过一次的规则，下一件工作中 | **遵守** | 没遵守 | 遵守（批准 2 次、合并 3 次之后） |

<details>
<summary>怎么测的</summary>

<sub>三个工具于 2026-12-21 用同一个模型（Claude Sonnet）和同样的请求各测一次，Dendra 的内存和程序大小于 2026-12-26 用当前版本重新测过。在那之后 A 公司和 B 公司可能有变化。内存是不含智能体的程序本身的数值。A 公司和 B 公司的磁盘占用包含数据和安装时产生的缓存，其中 B 公司约 0.5GB 是另外下载的 Claude Code。时间从首次运行算到第一个回答：A 公司包含 3 分钟安装，以及 Windows 初始设置卡住后绕过它花的时间；B 公司包含首次下载和约 1 分钟设置。Dendra 的可执行文件是事先下载好的。表里列的是 Dendra 表现突出的项目。同样三件工作，Dendra 0.2.1 用了 15 次点击和约 $0.41，B 公司用了 14 次点击和约 $0.15。</sub>

</details>

## 需要知道的事

- **在你自己的电脑上运行。** 不用注册会员，没有 Dendra 服务器，也不追踪使用情况。交代的工作所需的文字，会发给你在用的 Claude 或 Codex。
- **费用从你自己的套餐里出。** Claude 做的工作花了多少，每张卡片上都看得到。
- **不会自己跑。** 用订阅时，预约的工作只做好准备，要人按下开始才会运行。
- **可以和团队一起用。** 连上私有的 GitHub 或 GitLab 仓库，大家看到的就是同一个看板和同一份知识。
- 界面有韩语和英语。建议内存 8GB。

命令、结构和权限的运作方式见[指南](GUIDE.md)（英语）。查看这个仓库的 AI 智能体也请从那里开始。

## 许可证

[MIT](LICENSE)，Copyright (c) 2026 FraxGen Inc. 随附的字体、库和词义表的许可证见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

由开发了 [INGKM](https://ingkm.com) 和 [Hanjang](https://github.com/PavlovKim/hanjang) 的 FraxGen Inc. 制作。名字来自树突（dendrite），也就是神经细胞接收信号的部分。Claude 是 Anthropic 的产品，Codex 是 OpenAI 的产品，Dendra 是与这两家公司无关的独立项目。
