# 第三方代码与素材声明

本项目本体以 MIT 许可发布（见 [`LICENSE`](LICENSE)）。下列代码/素材来源亦为 MIT，
其版权归原作者所有；再分发时请保留本文件与各上游许可声明。

## 移植/参考的代码

| 模块 | 来源 | 许可 |
|---|---|---|
| 任务栏嵌入 / Explorer 自愈 / 多屏扩展 / GDI 绘制 / 托盘 / 菜单 | 作者自有项目 `bt-battery-bar` | MIT |
| 三窗口解析规则 / 各家端点 / OAuth（PKCE + 回环 + 刷新） | [`dsh-plugin-subscriptions`](https://github.com/V1ki/dsh-plugin-subscriptions) | MIT |
| 数据模型（套餐/金额双轨、缺失不填 0）/ 凭据存储 / 智谱·DeepSeek·OpenRouter 解析 | 作者自有项目 Quota Lens | MIT |

代码内的移植处均有注释标注来源（如 `dsh curlJson …`、`blue 原注释照搬`）。

## 供应商图标

`assets/logos/*.png` 是各 AI 服务商的**商标/标识**，仅用于在用户本机界面上识别
对应服务（指示性使用）。这些标识**不属于**本项目的 MIT 许可范围，其权利归各
服务商所有；本项目与各服务商无隶属或背书关系。

如需再分发（尤其是商业分发或修改后的发行版），请自行确认各标识的使用条款，
或用 `ProviderId::short_name()` 的字母 tile 回退方案替换
（见 `src/strip/logos.rs`：未配置资产的 provider 自动回退字母块）。

图标来源（均为各自服务的官方标识，仅做尺寸归一化为 32×32 PNG）：

| 文件 | 来源 |
|---|---|
| `magpie.png` | 本机安装的 magpie 应用图标 |
| `qoder-cn.png` | 本机安装的 Qoder 应用图标（`resources/app-icon.ico`） |
| `minimax-code.png` | MiniMax 官网 favicon（`www.minimaxi.com/favicon.ico`） |

`qoder-cn` / `minimax-code` 只作为 **magpie 上游品牌**的标识使用（条/面板按
`ProviderSnapshot::brand` 贴图），不是 quota-bar 自己的 provider。

## 依赖

Rust 依赖清单与版本见 `Cargo.lock`；各 crate 的许可见其仓库。
其中 `windows`（MIT OR Apache-2.0）、`ureq`/`rustls`/`ring`（MIT OR Apache-2.0）、
`keyring`（MIT OR Apache-2.0）、`serde`/`serde_json`（MIT OR Apache-2.0）、
`png`（MIT OR Apache-2.0）、`tungstenite`（MIT OR Apache-2.0）。
