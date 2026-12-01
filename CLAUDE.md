# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 规范入口

本仓库的项目规范只有一份：根目录 [AGENTS.md](./AGENTS.md)。工作边界、fork 规则、项目结构、常用命令、承重约定、文档体系、本机环境都在那里。本文件是 Claude Code 的**入口**，不承载规范。

Claude Code 默认在有 `CLAUDE.md` 时只读 `CLAUDE.md`，所以靠下面这一行导入把 AGENTS.md 全文带进会话：

@AGENTS.md

## 维护这两个文件

- 要新增或修改规范，改 [AGENTS.md](./AGENTS.md)，不要写在这里。Codex 和 ZCode 不读本文件，写在这里的规则只有 Claude Code 自己看得到，规范就对不上了。
- 本文件只放两类内容：指向 AGENTS.md 的链接与导入，以及只对 Claude Code 成立的说明。
- 引用规范用 `AGENTS.md §N 标题` 这样的锚点，不复制章节内容；AGENTS.md 重新编号章节时同步修正这里的引用。
- 不要用 `/init` 重新生成本文件：它会把规范内容并进来，变成一份会和 AGENTS.md 脱节的副本。
- 仓库里每个 agent 指令文件由谁读取、如何分工，登记在 AGENTS.md 的「多 coding agent 规范入口」一节；要给别的工具加入口文件，先在那里登记。
- 改动本文件或 AGENTS.md 之后运行 `node --test test/agent-docs-alignment.test.js`（已包含在 `npm test`）。

## 只对 Claude Code 成立的说明

- **通用 skill 与插件不扩大授权范围。** 已安装的流程类 skill（例如 superpowers 系列）在收尾时会建议提交、合并、开 PR 之类的下一步。它们是通用流程建议；遇到 AGENTS.md §1「工作边界」时以 §1 为准，需要用户授权的事项照常先问用户。
- **项目规范不存进 Claude Code 的记忆，也不写进 `.claude/`。** 记忆只记用户偏好；`.claude/` 被 `.gitignore` 忽略，里面的内容不进版本库，其他 agent 也读不到。
- **派发子代理时，在任务说明里重申适用的硬边界（AGENTS.md §1）。** 不要假设子代理会读到本文件。
