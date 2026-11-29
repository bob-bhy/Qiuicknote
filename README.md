# 随手记（QuickNote）

Windows 和 Mac 通用的随手记软件：按一下快捷键记一句话，AI 整理成待办，到时间提醒你，不点完成就不会消失。

## 怎么用

- **记一条**：在任何地方按 `Ctrl+Shift+空格`（Mac 上是 `⌘+Shift+空格`），弹出输入框，打一句话按回车。例如：
  - `GB-LC 这个客户记得要下周三给报价` → 下周三 9:00 提醒
  - `周五前给王总报价` → 截止周五 18:00，周四 9:00 先提醒一次
  - `提醒我 L-SLA-261126-FT 得发货了` → 没说时间，今天 17:00 提醒（过了 17:00 就是明天 9:00），卡片标黄提醒你确认
  - `研究一下这个 AI 报价工具` → 只是想法，放进「稍后处理」，不提醒
- **刚复制的内容**：10 秒内复制过的文字，按快捷键时会自动填进输入框。
- **提醒**：到点后屏幕右下角弹出提醒，三个按钮：完成 / 1 小时后 / 明天。不处理的话每 2 小时再提醒一次（晚上 8 点到早上 9 点不打扰）。电脑关机时错过的提醒，开机后马上补上。
- **主窗口**：今天 / 未来 7 天 / 稍后处理 / 全部待办 / 已完成，按分类查看，按单号搜索。点托盘（菜单栏）图标打开。

## 设置 AI

打开主窗口 → 左下角「设置」→ 选服务商，粘贴 API Key → 点「用例句测试」→ 保存。

| 服务商 | 申请 API Key | 默认模型 |
| --- | --- | --- |
| DeepSeek | https://platform.deepseek.com/api_keys | deepseek-chat |
| 通义千问（阿里云百炼） | https://bailian.console.aliyun.com/ | qwen-plus |
| 智谱 GLM | https://open.bigmodel.cn/usercenter/apikeys | glm-4-flash |
| OpenAI | https://platform.openai.com/api-keys | gpt-4o-mini |
| Google Gemini | https://aistudio.google.com/apikey | gemini-2.0-flash |

可以再选一个「备用」服务商，主的调不通时自动换。模型名可以在设置里改成各家更新的模型。没设置 AI 时也能用，只是按本地规则识别时间，标题就是原话。

你手动改过的标题、分类、时间会作为例子带给 AI，用得越久整理得越准。

## 数据放在哪

全部存在本机，不上传任何服务器（只有发给 AI 整理的那一句话会发给你选的 AI 服务商）。

- Mac：`~/Library/Application Support/com.bobbhy.quicknote/`
- Windows：`%APPDATA%\com.bobbhy.quicknote\`

`quicknote.db` 是待办数据，`settings.json` 是设置（含 API Key）。

## 安装

安装包由 GitHub Actions 自动打包：打开仓库的 **Actions** 页面 → 最新一次「测试并打包安装包」→ 页面底部 Artifacts 下载 `quicknote-mac`（.dmg）或 `quicknote-windows`（.msi / .exe）。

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
- `src/`：三个窗口的界面（`capture` 快捷键输入框、`main` 主窗口、`reminder` 提醒弹窗）
