# 随手记（QuickNote）

Windows 和 Mac 通用的随手记软件：按一下快捷键记一句话，AI 整理成待办，到时间提醒你，不点完成就不会消失。

## 怎么用

- **记一条**：在任何地方按 `Ctrl+Shift+空格`（Mac 上是 `⌘+Shift+空格`），弹出输入框，打一句话按回车。例如：
  - `GB-LC 这个客户记得要下周三给报价` → 下周三 9:00 提醒
  - `周五前给王总报价` → 截止周五 18:00，周四 9:00 先提醒一次
  - `提醒我 L-SLA-261126-FT 得发货了` → 没说时间，放进「稍后处理」，想好时间再设置（设置里可以改成「今天 17:00 提醒」）
  - `研究一下这个 AI 报价工具` → 只是想法，放进「稍后处理」，不提醒
- **输入时预览**：边输入边显示会排到哪天几点；回车记完会跳到这条所在的位置并高亮。
- **刚复制的内容**：10 秒内复制过的文字，按快捷键时会自动填进输入框。
- **提醒**：到点后屏幕右下角弹出提醒，三个按钮：完成 / 1 小时后 / 明天。不处理的话每 2 小时再提醒一次（晚上 8 点到早上 9 点不打扰）。电脑关机时错过的提醒，开机后马上补上。
- **主窗口**：今天 / 接下来（以后所有有时间的待办，按日期排）/ 日历 / 稍后处理 / 全部待办 / 已完成，按分类查看，按单号搜索。点托盘（菜单栏）图标打开。
- **修改**：点标题直接改标题；点时间改时间和分类（有「明天 9:00」「下周一 9:00」等快捷按钮）；鼠标移到一条上可以置顶、推到明天、删除。
- **分类**：左边栏「分类」旁点 + 添加；鼠标移到分类上可以改名、删除；设置里还能调整顺序。改名后已有的待办跟着改。
- **完成**：点左边的圆圈打勾，底部提示里可以「撤销」。「今天」右上角显示今天完成了几件、还剩几件，全部做完有个小庆祝。
- **本周计划**：左边栏「本周计划」，每周一张，默认四栏：重点跟进客户 / 待付款客户 / 待发货 / 开发 & 激活（设置里可以增删改名、调顺序）。点「加一行」写，回车接着写下一行；点文字就能改；从 Excel 复制一列可以直接粘贴成多行。做完点圆圈划掉（不会消失）。每周一上周没做完的自动带过来，标着「上周带来」。某一行可以点铃铛设提醒，到点和待办一样弹出，完成后这一行也划掉；一行里的客户代号在待办里也出现时会显示「N 条待办」。周一 9:00 提醒定计划，周五 17:00 提醒回顾（设置里可以关）。右上角 ‹ › 翻看往周和下周。
- **回顾**：左边栏底部是连续记录天数和最近几个月的小热力图，点开是「回顾」页：记录 / 完成热力图、本周记了多少、按时完成率、最近 30 天各分类记了多少、里程碑。
- **主窗口快捷键**：`/` 或 `Ctrl+N`（Mac 上 `⌘N`）开始记一条，`Ctrl+F`（`⌘F`）搜索，`Esc` 取消。

## 设置 AI

打开主窗口 → 左下角「设置」→ 选服务商，粘贴 API Key → 点「用例句测试」→ 保存。

| 服务商 | 申请 API Key | 默认模型（快、便宜） | 最强 |
| --- | --- | --- | --- |
| DeepSeek | https://platform.deepseek.com/api_keys | deepseek-flash | deepseek-v4-pro |
| 通义千问（阿里云百炼） | https://bailian.console.aliyun.com/ | qwen3.8-flash | qwen4-max |
| 智谱 GLM | https://open.bigmodel.cn/usercenter/apikeys | glm-5.3-flash | glm-5.3 |
| OpenAI | https://platform.openai.com/api-keys | gpt-6.2-sol | gpt-6.2-astra |
| Google Gemini | https://aistudio.google.com/apikey | gemini-4-hydrogen | gemini-4-carbon |

（2026 年 11 月各家的最新模型。）整理一句话用默认的快模型就够了。各家出了新模型时，在设置里点「获取模型列表」直接从服务商那里选，不用等软件更新。可以再选一个「备用」服务商，主的调不通时自动换。没设置 AI 时也能用，只是按本地规则识别时间，标题就是原话。

你手动改过的标题、分类、时间会作为例子带给 AI，用得越久整理得越准。

## 数据放在哪

全部存在本机，不上传任何服务器（只有发给 AI 整理的那一句话会发给你选的 AI 服务商）。

- Mac：`~/Library/Application Support/com.bobbhy.quicknote/`
- Windows：`%APPDATA%\com.bobbhy.quicknote\`

`quicknote.db` 是待办数据，`settings.json` 是设置（含 API Key）。

## 安装

到 [Releases 发布页](https://github.com/bob-bhy/Qiuicknote/releases/latest) 下载：Windows 用 `QuickNote_版本号_x64-setup.exe`，Mac 用 `QuickNote_版本号_universal.dmg`。

装好之后不用再来下载：软件启动后和每隔 6 小时会检查一次新版本，主窗口顶部出现「有新版本」时点「现在更新」，会自动下载、安装并重新打开（数据和设置都保留）。也可以在「设置 → 版本与更新」里手动检查。新版本只从本仓库的发布页下载，并核对文件大小和 SHA-256。

**发布新版本**：把 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 里的版本号改大，在 `release-notes.md` 写这一版的更新内容（会显示在软件的更新提示里），合并到 `main`。GitHub Actions 打包、在 Windows 和 Mac 上试跑通过后自动发布 `v版本号`。版本号没改就不会重复发布。

安装包没有做苹果和微软的签名，第一次打开会有提示：

- **Mac**：提示「无法验证开发者」时，在「访达 → 应用程序」里右键点 QuickNote → 打开 → 打开。如果提示「已损坏」，在终端运行 `xattr -cr /Applications/QuickNote.app` 再打开。
- **Windows**：出现「Windows 已保护你的电脑」时，点「更多信息」→「仍要运行」。

## 开发

需要 Rust 和 Node.js 22。

```bash
npm install
npm run dev               # 本地运行
cd src-tauri && cargo test # 运行测试（时间识别、提醒规则、数据存储）
```

技术：Tauri 2（Rust）+ 原生 HTML/JS + SQLite。代码结构：

- `src-tauri/src/timeparse.rs`：本地时间识别和提醒排期规则
- `src-tauri/src/ai.rs`：AI 整理（OpenAI 兼容接口）
- `src-tauri/src/db.rs`：本地存储
- `src-tauri/src/lib.rs`：窗口、托盘、快捷键、定时提醒
- `src-tauri/src/update.rs`：自动更新
- `src/`：三个窗口的界面（`capture` 快捷键输入框、`main` 主窗口、`reminder` 提醒弹窗）
