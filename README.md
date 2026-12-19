# Casurea Tools

多功能便携工具箱，将日常工具收于一处，界面简洁，解压即用，配置与数据随程序走

[快速开始](#快速开始) · [使用说明](#使用说明) · [本地开发](#本地开发) · [项目结构](#项目结构)

## 快速开始

### 选择压缩包

当前提供 **Windows x64** 构建。两种便携包的功能相同，区别仅在运行库的打包方式

| 文件名后缀                  | 内容                           | 适用场景                 |
|------------------------|------------------------------|----------------------|
| `static-portable.zip`  | 静态链接的主程序和 `data/locales/` 目录 | 解压后直接添加语言包           |
| `dynamic-portable.zip` | 主程序、语言包目录和 VC 运行库 DLL        | 需要动态链接版本时使用，保留随包 DLL |

## 使用说明

### 快捷搜索

按 `Ctrl + K` 打开搜索框，输入名称、中文拼音或首字母。例如输入 `设置`、`shezhi` 或 `sz` 都能找到设置页

用 `↑` 和 `↓` 选择结果，按 `Enter` 打开，按 `Esc` 关闭搜索框

### 工具一览

| 分类  | 工具          | 用法                                                                                                                                                                   |
|-----|-------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| 转换  | JSON / YAML | 在任一栏输入单个文档，另一栏自动转换。可校验、格式化、选择 2、4 或 8 个空格缩进，或输出紧凑 JSON；格式化 YAML 时保留注释                                                                                                |
| 转换  | Unix 时间戳    | 选择秒或毫秒后双向转换时间戳与日期时间。可切换本地时间、UTC 和自定义时差，支持负时间戳                                                                                                                        |
| 转换  | 进制转换        | 选择 2–36 进制并输入带符号或无符号的整数，最多 16,384 位。可分别复制二、八、十、十六及自定义进制的完整结果                                                                                                         |
| 转换  | Cron 表达式    | 选择 Unix 五字段、含秒六字段或 Quartz 六、七字段。手写表达式或逐项设置规则，预览未来 5 次触发时间                                                                                                            |
| 编解码 | HTML        | 在原文与 HTML 实体之间转换，识别常见命名实体及十进制、十六进制数字实体，解码后的标签按普通文本显示                                                                                                                 |
| 编解码 | URL         | 按完整 URL、组件或表单编解码。只有表单模式将 `+` 解码为空格                                                                                                                                   |
| 编解码 | Base64 文本   | 选择标准或 URL Safe 字母表，设置 `=` 填充和输出换行，并按所选字符编码处理文本                                                                                                                       |
| 编解码 | 文本 GZip     | 在文本与 GZip + Base64 之间转换，支持 UTF-8、GBK、GB18030、UTF-16 和 1–9 压缩等级，校验串联成员、CRC 与完整性，失败保留上次结果                                                                              |
| 编解码 | Base64 图片   | 打开或拖入 PNG、JPEG、WebP、BMP、GIF、ICO 静态图片，生成纯 Base64 或 Data URI。也可粘贴编码，预览并保存还原的图片                                                                                         |
| 生成  | 哈希散列        | 输入文本或拖入多个文件，同时计算 MD5、SHA-1、SHA-256 和 SHA-512。可启用 HMAC，输出小写或大写 Hex、Base64，并粘贴期望值进行校验                                                                                  |
| 生成  | 密码生成        | 使用系统安全随机源，设置长度、数量、字符类别及排除字符，可要求每类至少包含一个字符，结果默认遮挡                                                                                                                     |
| 生成  | UUID 生成     | 批量生成 v4、v7，调整大小写、连字符和花括号；v5 固定生成单个结果，相同命名空间和名称始终得到同一 UUID                                                                                                            |
| 生成  | 乱数假文        | 精确按段落、单词或句子数量生成 Lorem ipsum，可选固定开头，支持复制与另存文本                                                                                                                         |
| 生成  | SSH 密钥      | 手动生成 Ed25519、ECDSA P-256 / P-384 / P-521 或 RSA 2048 / 3072 / 4096 密钥，支持注释、口令确认，分别复制和导出 OpenSSH 公私钥，也可打包导出 ZIP，私钥默认遮挡                                                 |
| 文本  | 文本对比        | 分别输入原文与新文本，或同时拖入两个文件。按行查看增删和行内修改，可忽略大小写、首尾空白或统一换行符，支持只看差异、逐处跳转及同步滚动                                                                                                  |
| 文本  | 字符串处理       | 十三种大小写与命名转换、五种稳定行排序，先预览再应用，支持全文或选区、一次撤销与重做、Unicode 光标统计及可查找排序复制的词和字符分布表                                                                                              |
| 网络  | 代理检测        | 按行解析代理配置，未声明协议时依次尝试 SOCKS5、SOCKS4、HTTP 和 HTTPS。结果列表显示协议、IP、端口、账号、密码、Ping 延迟和 TCP 延迟，无效行只计数。并发数默认 16，可设为 1–256，停止后保留已完成的结果                                            |
| 网络  | ASN CIDR 获取 | 按单个 ASN 查询 RIPEstat 或筛选本地路由，IPv4、IPv6 列表可分别复制或导出为 TXT。手动列表合并 IPv4，同时保留 IPv6                                                                                          |
| 网络  | 端口检测        | 留空查看本机全部 TCP 监听和 UDP 绑定端口，或输入 `80,443,8000-8100`。可查看进程与服务、导出 TXT 或 CSV，运行中可取消并清空，单选后右键或从底部确认结束进程                                                                     |
| 网络  | API 调试      | 多标签发送 HTTP(S) 请求，使用一层文件夹显式保存请求；提供参数、Headers、五种正文、Basic / Bearer / API Key、超时与有界响应，并支持 Pretty、Raw、Headers、Image 和 Hex 查看                                              |
| 网络  | 文件共享        | 启动本机只读 HTTP 服务，同时监听 IPv4 与 IPv6；按访问策略列出硬件网卡上的本机 IPv4／IPv6 地址并过滤虚拟网卡、临时 IPv6 与仅本机有效的 IPv6 链路本地地址，每条可点击打开并独立复制；网页支持目录导航与页码直达、文本／图片／视频／音频预览、单文件流式下载和 Range；默认仅允许指定内网网段，运行中可调整外网访问与可信 CIDR，停止、移除或收紧规则会取消在途传输 |
| 系统  | 窗口检视        | 按住「选取窗口」拖到目标，可查看本程序及其他程序的窗口句柄、标题、窗口类名与类值、样式常量、父窗口与所有者窗口、线程、进程、实例与模块信息。选中后每秒刷新并可随时清空停止刷新，也可限定顶层窗口、切换数值进制并复制全部字段                                                       |
| 图片  | 图片压缩        | 添加单张、多张图片或文件夹，按原格式重新编码，设置适用的质量或压缩级别，比较原图、结果大小和增减比例，处理后另行保存                                                                                                           |
| 图片  | 格式转换        | 批量转换 JPEG、PNG、WebP、BMP、ICO、静态 GIF、TIFF、TGA 和 QOI，支持缩放、透明背景处理、单尺寸及多尺寸 ICO，已有 ICO 可切换和提取图层                                                                             |

### 添加语言包

将 UTF-8 编码的 TOML 文件放入程序旁的 `data/locales/`，在设置中单击「重新扫描」并选择语言。文件名可自定，语言标识和显示名称来自 `[meta]`

下面的示例只翻译了首页名称，其他词条会回退到简体中文

```toml
[meta]
locale = "fr-FR"
name = "Français"
schema_version = 1

[nav]
home = "Accueil"
```

程序优先采用外置译文，缺少的词条依次查找同语言的内置词典和默认简体中文词典。新版语言包新增的未知元数据、分组或词条会被当前版本忽略，不会影响其余已知译文加载；已翻译的已知词条需保留原有占位符。同一语言有多个外置文件时，程序会提示冲突并停用这一组覆盖

## 本地开发

在 Windows x64 上安装 Rust MSVC 工具链、Visual Studio C++ x64 构建工具和 Windows SDK。Rust 工具链及 `rustfmt`、`clippy` 组件见 [rust-toolchain.toml](rust-toolchain.toml)；只有运行发布脚本的模拟测试才需要 Node.js

运行桌面程序：
```powershell
cargo run --locked --bin CasureaTools
```

检查 Rust 代码格式，不修改文件：
```powershell
cargo fmt --all --check
```

检查全部 Rust 编译目标的 Clippy 问题，发现警告即失败：
```powershell
cargo clippy --locked --all-targets -- -D warnings
```

运行完整测试，包括单元测试、集成测试、离屏界面交互和启动自检：
```powershell
cargo test --locked
```

模拟正式发布流程，检查标签、产物、上传与失败恢复逻辑，不发起真实发布：
```powershell
node --test .github/actions/publish/publish.test.cjs
```

只做编译与类型检查，不链接运行、不执行测试：
```powershell
cargo check --locked
```

只运行离屏界面测试，并将截图输出到 `target/preview/`：
```powershell
cargo test --locked preview::render_initial_pages_and_responsive_states -- --nocapture
```

单独运行默认跳过的 OpenSSH 兼容性测试，需要 `ssh-keygen`：
```powershell
cargo test --locked independent_openssh_compatibility_all_parameters_and_passphrases -- --ignored --nocapture
```

对当前构建运行应用自检，不打开窗口，以退出码判断结果：
```powershell
cargo run --locked --bin CasureaTools -- --self-check
```

构建并校验开发渠道的静态、动态便携包，通过后写入 `dist/`：
```powershell
cargo run --locked --no-default-features --bin package -- local
```

在本地构建并校验正式渠道产物，标签格式为 `年.月.日.序号`：
```powershell
cargo run --locked --no-default-features --bin package -- release 2026.12.14.1
```

## 项目结构

| 目录                                                            | 职责                                        |
|---------------------------------------------------------------|-------------------------------------------|
| [src/main.rs](src/main.rs) 和 [src/lib.rs](src/lib.rs)         | 桌面程序入口与静态、动态便携包共用的程序库                     |
| [src/app.rs](src/app.rs) 和 [src/app](src/app)                 | 窗口生命周期、界面回调、后台任务、窗口位置与页面导航                |
| [src/pages](src/pages) 和 [src/ui](src/ui)                     | 各页面、公共控件、布局和主题                            |
| [src/tools](src/tools)                                        | 工具页面、处理逻辑和公共编辑器                           |
| [src/services](src/services)                                  | 配置、语言、搜索、编码、后台任务、日志与单实例管理                 |
| [src/platform](src/platform)                                  | 系统接口与设备信息采集                               |
| [src/preview](src/preview) 和 [src/preview.rs](src/preview.rs) | 离屏界面渲染、交互检查与页面截图测试                        |
| [tests](tests)                                                | 进程级启动自检和跨模块回归测试                           |
| [assets](assets)                                              | 图标、语言包、导航清单和版本日志                          |
| [build.rs](build.rs)                                          | Slint 界面、词典、关于页图片、Windows 资源与 MSVC 主线程栈配置 |
| [src/bin/package](src/bin/package) 和 [.github](.github)       | 本地打包、产物校验与正式发布                            |

<details>
<summary>展开完整源码目录</summary>

```text
CasureaTools/
├── .github/
│   ├── actions/
│   │   ├── build/action.yml        Windows 检查、缓存与便携包构建
│   │   └── publish/
│   │       ├── action.yml          发布入口
│   │       ├── publish.cjs         校验产物并发布正式版本
│   │       └── publish.test.cjs    发布流程模拟测试
│   └── workflows/
│       ├── ci.yml                  默认分支检查、开发包与缓存预热
│       └── release.yml             正式标签工作流
├── assets/
│   ├── about/
│   │   └── changelog.md            关于页版本日志
│   ├── i18n/
│   │   ├── zh-CN.toml              默认简体中文词典
│   │   └── en-US.toml              英文词典
│   ├── icons/
│   │   ├── app.ico                 Windows 应用图标
│   │   └── app-mark.png            窗口图标和关于页标志
│   └── navigation.toml             可用页面、图标及导航顺序
├── src/
│   ├── main.rs                     桌面程序入口
│   ├── lib.rs                      两种便携包共用的桌面程序库
│   ├── app.rs                      窗口生命周期、界面回调和后台任务
│   ├── app/
│   │   ├── geometry.rs             窗口位置、缩放和多屏恢复
│   │   └── navigation.rs           页面注册和搜索索引构建
│   ├── bin/package/
│   │   ├── archive.rs              ZIP 写入
│   │   ├── main.rs                 编译、打包与解压启动自检
│   │   └── pe.rs                   可执行文件、版本资源和依赖检查
│   ├── pages/
│   │   ├── about/
│   │   │   ├── markdown.rs         Markdown 解析与原生排版数据
│   │   │   ├── markdown.slint      Markdown 区块、表格与链接交互
│   │   │   ├── mod.rs              内嵌图片加载与链接跳转
│   │   │   └── page.slint          关于页
│   │   ├── home/
│   │   │   ├── model.rs            硬件行模型、复制规则和占位布局
│   │   │   └── page.slint          首页布局和交互
│   │   └── settings/
│   │       └── page.slint          设置页
│   ├── platform/
│   │   ├── mod.rs                  平台模块入口
│   │   ├── pinyin.rs               系统拼音转换
│   │   ├── system_info.rs          设备信息汇总与格式化
│   │   └── windows/
│   │       ├── mod.rs              Windows 采集入口
│   │       ├── devices/
│   │       │   └── storage.rs      存储设备信息
│   │       ├── devices.rs          设备枚举与筛选
│   │       ├── firmware.rs         固件与内存信息
│   │       ├── graphics.rs         显卡和显示器信息
│   │       ├── ports.rs            本机端口表、服务及进程信息与归属校验
│   │       ├── window_info.rs      窗口拖选、高亮和窗口信息采集
│   │       └── window.rs           最大化启动与普通窗口位置保留
│   ├── services/
│   │   ├── cidr.rs                 IPv4／IPv6 CIDR 解析、规范化与精确匹配
│   │   ├── config.rs               偏好设置、配置校验和恢复
│   │   ├── encoding.rs             字符编解码和错误定位
│   │   ├── file_share_store.rs     共享引用、策略、备份与版本保护
│   │   ├── instance.rs             单实例与窗口唤起
│   │   ├── jobs.rs                 后台任务调度与取消
│   │   ├── locale.rs               词典加载、校验与逐项回退
│   │   ├── log.rs                  诊断日志
│   │   ├── mod.rs                  服务模块入口
│   │   ├── path_service.rs         便携目录和路径检查
│   │   └── search.rs               搜索匹配与排序
│   ├── tools/
│   │   ├── codec/
│   │   │   ├── base64_image/
│   │   │   │   ├── mod.rs          Base64 图片编码、还原、预览和保存
│   │   │   │   └── page.slint      Base64 图片页面
│   │   │   ├── base64_text/
│   │   │   │   └── mod.rs          Base64 文本编解码
│   │   │   ├── html/
│   │   │   │   └── mod.rs          HTML 实体编解码
│   │   │   ├── gzip/
│   │   │   │   ├── codec.rs        有界 GZip、Base64 与严格字符编解码
│   │   │   │   ├── mod.rs          GZip 后台任务与包内自检
│   │   │   │   ├── page.slint      文本 GZip 页面
│   │   │   │   └── tests.rs        完整性、多成员、编码与限额测试
│   │   │   ├── url/
│   │   │   │   └── mod.rs          URL、组件和表单编解码
│   │   │   └── mod.rs              编解码工具注册
│   │   ├── convert/
│   │   │   ├── cron/
│   │   │   │   ├── mod.rs          Cron 页面交互、校验与触发预览
│   │   │   │   ├── page.slint      Cron 表达式页面
│   │   │   │   └── schedule.rs     Cron 方言、字段规则和调度计算
│   │   │   ├── json_yaml/
│   │   │   │   ├── mod.rs          JSON / YAML 无损转换与格式化
│   │   │   │   └── tests.rs        JSON / YAML 边界测试
│   │   │   ├── radix/
│   │   │   │   ├── mod.rs          2–36 进制大整数转换
│   │   │   │   └── page.slint      进制转换页面
│   │   │   ├── timestamp/
│   │   │   │   ├── mod.rs          时间戳、日期和时区双向转换
│   │   │   │   └── page.slint      Unix 时间戳页面
│   │   │   ├── mod.rs              转换工具注册
│   │   │   └── results.slint       转换结果共用布局
│   │   ├── generate/
│   │   │   ├── hash/
│   │   │   │   ├── digest.rs       哈希、HMAC 计算与结果校验
│   │   │   │   ├── mod.rs          文本和多文件哈希页面逻辑
│   │   │   │   └── page.slint      哈希散列页面
│   │   │   ├── password/
│   │   │   │   ├── mod.rs          安全随机密码生成和规则冲突检查
│   │   │   │   └── page.slint      密码生成页面
│   │   │   ├── lorem/
│   │   │   │   ├── mod.rs          有界随机假文、数量校验与包内自检
│   │   │   │   └── page.slint      乱数假文页面
│   │   │   ├── uuid/
│   │   │   │   ├── mod.rs          v4、v5 和 v7 UUID 生成
│   │   │   │   └── page.slint      UUID 生成页面
│   │   │   ├── ssh_key/
│   │   │   │   ├── archive.rs      公私钥 ZIP 打包与独立读取验证
│   │   │   │   ├── core.rs         SSH 密钥算法与口令加密
│   │   │   │   ├── core/tests.rs   取消、熵源失败与独立 OpenSSH 兼容测试
│   │   │   │   ├── files.rs        限制私钥权限与保留同名文件的导出
│   │   │   │   ├── mod.rs          SSH 后台任务与会话管理
│   │   │   │   └── page.slint      SSH 密钥页面
│   │   │   ├── mod.rs              生成工具注册和数量校验
│   │   │   └── results.slint       生成结果共用布局
│   │   ├── network/
│   │   │   ├── api/
│   │   │   │   ├── actions.rs       请求发送、取消和文件夹及请求保存
│   │   │   │   ├── assemble.rs      参数、Headers、鉴权与五种正文组装
│   │   │   │   ├── check.rs         便携包 API 协议与存储自检
│   │   │   │   ├── edit.rs          会话草稿、参数表格与设置编辑
│   │   │   │   ├── mod.rs           API 会话、任务取消与固定事件日志
│   │   │   │   ├── model.rs         一层文件夹、已保存请求、标签和响应
│   │   │   │   ├── page.slint       API 工作台页面
│   │   │   │   ├── store.rs         单文件工作区、校验与原子备份
│   │   │   │   ├── transport.rs     HTTP、重定向、解压、限额与取消
│   │   │   │   ├── view.rs          文件夹树、请求字段和响应视图
│   │   │   │   └── workspace.rs     一层文件夹、显式保存与请求复制删除
│   │   │   ├── file_share/
│   │   │   │   ├── activity.rs      活动传输、取消令牌、访客与有界历史
│   │   │   │   ├── mod.rs           共享会话、配置回滚、运行状态与启停
│   │   │   │   ├── model.rs         来源准入、共享视图与传输状态
│   │   │   │   ├── page.slint       共享配置、地址和传输页面
│   │   │   │   ├── path.rs          受限打开、组件校验与目录枚举
│   │   │   │   └── server.rs        双栈监听、HTTP、Range 与三语网页
│   │   │   ├── asn_cidr/
│   │   │   │   ├── mod.rs          路由查询、导入与导出
│   │   │   │   ├── page.slint      ASN CIDR 获取页面
│   │   │   │   ├── ripe.rs         RIPEstat 查询与响应解析
│   │   │   │   ├── routes.rs       路由解析、统计与网段合并
│   │   │   │   └── tests.rs        路由解析和分组测试
│   │   │   ├── open_port/
│   │   │   │   ├── mod.rs          端口范围校验、查询与刷新
│   │   │   │   └── page.slint      本机端口检测与结束进程确认
│   │   │   ├── proxy_check/
│   │   │   │   ├── check.rs        代理可用性检测和失败原因
│   │   │   │   ├── config.rs       代理配置解析
│   │   │   │   ├── mod.rs          代理检测任务、凭据列和有效结果统计
│   │   │   │   └── page.slint      代理检测页面
│   │   │   ├── mod.rs              网络工具注册
│   │   │   ├── results.rs          结果排序、查找、复制与导出
│   │   │   └── results.slint       共用结果表和右键菜单
│   │   ├── system/
│   │   │   ├── window_info/
│   │   │   │   ├── mod.rs          窗口选取、定时刷新、复制与状态展示
│   │   │   │   └── page.slint      窗口检视页面
│   │   │   └── mod.rs              系统工具注册
│   │   ├── image/
│   │   │   ├── compress/
│   │   │   │   └── page.slint      图片压缩页面
│   │   │   ├── convert/
│   │   │   │   └── page.slint      图片格式转换页面
│   │   │   ├── codec.rs            静态图片解码、编码、缩放与 ICO 图层
│   │   │   ├── codec_tests.rs      格式读写、透明度、元数据与边界回归测试
│   │   │   ├── files.rs            目录展开、队列限制与原子避重保存
│   │   │   ├── mod.rs              图片队列、后台处理、预览及避重保存
│   │   │   └── page.slint          两页共用的队列、预览和参数布局
│   │   ├── text/
│   │   │   ├── diff/
│   │   │   │   ├── compare.rs      行级与行内文本差异计算
│   │   │   │   ├── mod.rs          文本对比页面交互与任务调度
│   │   │   │   └── page.slint      文本对比页面
│   │   │   ├── strings/
│   │   │   │   ├── core.rs         Unicode 转换、排序、统计与分布
│   │   │   │   ├── core/tests.rs   字素、选区、换行与边界测试
│   │   │   │   ├── mod.rs          后台预览、统计与分布交付
│   │   │   │   └── page.slint      字符串处理页面
│   │   │   └── mod.rs              文本工具注册
│   │   ├── editor.rs               文本编辑、查找和文件导入导出
│   │   ├── editor_history.rs       文本与光标选区的替换事务及撤销历史
│   │   ├── mod.rs                  工具注册、文件读写和拖放分发
│   │   └── transform.rs            双栏转换与编解码
│   ├── ui/
│   │   ├── app.slint               主窗口和页面切换
│   │   ├── controls.slint          共用控件
│   │   ├── editor.slint            文本编辑器、行号和查找栏
│   │   ├── icons.slint             系统图标字形
│   │   ├── models.slint            界面数据类型
│   │   ├── search.slint            搜索浮层
│   │   ├── sidebar.slint           侧边栏
│   │   ├── theme.slint             主题色、动效时长和翻译绑定
│   │   ├── toolkit.slint           工具页标题栏、双栏布局和输入延时处理
│   │   └── transform.slint         双栏转换页面
│   ├── preview.rs                  离屏界面与交互测试
│   ├── preview/                    离屏测试的辅助场景
│   │   ├── about.rs                Markdown 内容、滚动与布局检查
│   │   ├── api.rs                  API 默认 Header、发送、取消、显式保存与布局检查
│   │   ├── images.rs               图片批处理、保存重试、ICO 图层和布局检查
│   │   ├── network.rs              网络工具页面和结果列表交互检查
│   │   ├── radix.rs                进制转换交互与复制检查
│   │   ├── sixth.rs                GZip、假文交互与多主题布局检查
│   │   ├── ssh.rs                  SSH 生成、私钥遮挡、偏好恢复与布局检查
│   │   ├── strings.rs              字符串事务、统计与分布交互检查
│   │   └── scroll.rs               双栏滚动和行号对齐检查
│   ├── product.rs                  产品名称
│   └── version.rs                  正式版本号校验
├── tests/
│   └── startup.rs                  Windows 主线程启动回归测试
├── build.rs                        编译界面、词典与关于页图片，配置 Windows 主线程栈
├── Cargo.lock                      依赖版本锁定
├── Cargo.toml                      工程定义和依赖
├── README.md                       使用和开发说明
└── rust-toolchain.toml             Rust 工具链与组件
```

</details>
