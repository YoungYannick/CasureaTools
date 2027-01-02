<div align="center">

<img src="./assets/icons/app.ico" alt="CasureaTools LOGO" width="112">

# Casurea Tools

多功能便携工具箱，将日常工具收于一处，界面简洁，解压即用，配置与数据随程序走

[快速开始](#快速开始) · [使用说明](#使用说明) · [本地开发](#本地开发) · [项目结构](#项目结构) · [许可](#许可)

<img src="./preview.png" alt="CasureaTools Preview">

</div>

## 快速开始

### 下载

在 [Releases](https://github.com/YoungYannick/CasureaTools/releases/latest) 下载最新版，按系统架构选择 `windows-x64` 或 `windows-arm64` 的静态或动态便携包

## 使用说明

### 工具一览

| 分类 | 工具 | 用法 |
| --- | --- | --- |
| 转换 | 结构化数据 | 自动识别、校验和转换 JSON、YAML 与 TOML 文档 |
| 转换 | Unix 时间戳 | 在 Unix 时间戳与指定时区的日期时间之间转换 |
| 转换 | 进制转换 | 将整数从一种进制转换为其他进制 |
| 转换 | Cron 表达式 | 编辑 Cron 表达式并预览接下来的触发时间 |
| 转换 | 单位换算 | 换算存储容量、数据传输速率和 CSS 长度单位 |
| 编解码 | HTML | 在普通文本与 HTML 实体之间转换 |
| 编解码 | URL | 对网址或其中的参数进行编码和解码 |
| 编解码 | Base64 文本 | 在文本与 Base64 编码之间转换 |
| 编解码 | Base64 图片 | 在图片与 Base64 字符串之间转换并预览图片 |
| 编解码 | 文本 GZip | 将文本压缩后编码为 Base64 字符串，或反向还原为原文 |
| 编解码 | JWT 解析器 | 离线查看 JWT 的头部、载荷和时间声明，编辑后可重新编码 |
| 生成 | 哈希散列 | 计算文本或文件的哈希值与 HMAC |
| 生成 | 密码生成 | 按指定的长度和字符规则批量生成随机密码 |
| 生成 | UUID 生成 | 批量生成 UUID，或根据命名空间和名称生成固定的 UUID |
| 生成 | 乱数假文 | 按指定篇幅生成 Lorem ipsum 占位文本 |
| 生成 | SSH 密钥 | 生成并导出 OpenSSH 公钥和私钥 |
| 文本 | 文本对比 | 对比两份文本并标出新增、删除和修改的行 |
| 文本 | 字符串处理 | 转换大小写和命名风格、按行排序或统计字词分布 |
| 文本 | Markdown | 编辑 Markdown 文档，预览排版并导出结果 |
| 文本 | 正则测试器 | 用正则表达式匹配文本，查看匹配位置和捕获分组 |
| 网络 | 代理检测 | 批量检测代理是否可用并查看延迟 |
| 网络 | ASN CIDR 获取 | 按 ASN 查询网段，或导入网段并合并导出 |
| 网络 | 子网计算器 | 根据 IP 地址和前缀计算网络地址、可用地址范围和地址数量 |
| 网络 | 端口检测 | 查看本机监听端口及占用进程，或扫描远程 TCP 端口并识别服务 |
| 网络 | 连接状态 | 查看本机网络连接、监听端点及关联进程 |
| 网络 | API 调试 | 发送 HTTP 请求并查看响应内容 |
| 网络 | 文件共享 | 通过本地网页共享文件或目录，并按需允许访客上传文件 |
| 系统 | 窗口检视 | 拖选桌面窗口，查看窗口属性及所属进程信息 |
| 系统 | 快捷入口 | 按分组查找并打开常用 Windows 系统管理入口 |
| 图片 | 图片压缩 | 批量压缩图片，比较文件大小并另存结果 |
| 图片 | 格式转换 | 将一批图片转换为指定的图片格式 |
| 图片 | 图片 EXIF | 查看图片元数据，或清除元数据后另存副本 |
| 图片 | 二维码 | 根据文本生成二维码，或识别图片中的二维码 |
| 图片 | 颜色选择器 | 从色盘或屏幕选取颜色并复制颜色值 |

### 添加语言包

将 UTF-8 编码的 TOML 文件放入程序旁的 `data/locales/`，在设置中单击「重新扫描」并选择语言。文件名可自定，语言标识和显示名称来自 `[meta]`

```toml
[meta]
locale = "fr-FR"
name = "Français"
schema_version = 1
aliases = ["fr"]

[nav]
home = "Accueil"
```

- `aliases` 可省略，用来列出同一语言的其他标识
- 每种语言只放一份外置语言包，翻译时保留原词条中的占位符
- 缺少的词条优先使用同语言的内置译文，没有对应译文时使用简体中文
- 文件共享网页会根据浏览器的语言偏好，从已加载的语言包中选择译文

## 本地开发

在 Windows x64 或 Windows ARM64 上安装 [Rust MSVC 工具链及组件](rust-toolchain.toml)、对应架构的 Visual Studio C++ 构建工具和 Windows SDK

| 任务 | 在仓库根目录执行 |
| --- | --- |
| 运行桌面程序 | `cargo run --locked --bin CasureaTools` |
| 应用自检（不打开窗口） | `cargo run --locked --bin CasureaTools -- --self-check` |
| 编译与类型检查 | `cargo check --locked` |
| 检查格式（不改文件） | `cargo fmt --all --check` |
| Clippy 检查（警告视为错误） | `cargo clippy --locked --all-targets -- -D warnings` |
| 完整测试（含离屏交互和启动自检） | `cargo test --locked` |
| 仅测试离屏界面 | `cargo test --locked preview::` |
| 测试离屏界面并保存全量截图 | `cargo test --locked -F png preview::` |
| 生成首页三主题宣传图 | `cargo test promotion -- --ignored` |
| OpenSSH 兼容性测试（需 `ssh-keygen`） | `cargo test --locked independent_openssh -- --ignored --nocapture` |
| 模拟发布（需 Node.js） | `node --test .github/actions/publish/publish.test.cjs` |
| 构建并校验开发包（默认全部架构） | `cargo run --locked --no-default-features --bin package -- local` |
| 仅构建并校验 x64 开发包 | `cargo run --locked --no-default-features --bin package -- local --arch x64` |
| 仅构建并校验 ARM64 开发包 | `cargo run --locked --no-default-features --bin package -- local --arch arm64` |
| 构建并校验正式包（默认全部架构） | `cargo run --locked --no-default-features --bin package -- release 2026.12.14.1` |
| 仅构建并校验 x64 正式包 | `cargo run --locked --no-default-features --bin package -- release 2026.12.14.1 --arch x64` |

- **截图**：默认只在内存中检查画面，完整测试和离屏测试均可加 `-F png` 保存全部截图到 `target/preview/`，`--all-features` 也会开启截图
- **打包**：`--arch` 接受 `x64` 或 `arm64`，省略时构建全部架构；每个架构生成静态和动态便携包，自检通过后写入 `dist/x64/` 或 `dist/arm64/`
- **发布**：正式包标签按 `年.月.日.序号` 替换，两个架构的四个包聚合为总清单和总校验和

## 项目结构

| 目录                                                            | 职责                                        |
|---------------------------------------------------------------|-------------------------------------------|
| [src/main.rs](src/main.rs) 和 [src/lib.rs](src/lib.rs)         | 桌面程序入口与静态、动态便携包共用的程序库                     |
| [src/app](src/app)                                            | 窗口生命周期、界面回调、后台任务、窗口位置与页面导航                |
| [src/pages](src/pages) 和 [src/ui](src/ui)                     | 各页面、公共控件、托盘菜单、只读 Markdown 排版、布局和主题     |
| [src/tools](src/tools)                                        | 工具页面、处理逻辑和公共编辑器                           |
| [src/services](src/services)                                  | Markdown 解析、配置、语言、搜索、编码、后台任务、日志与单实例管理     |
| [src/platform](src/platform)                                  | 系统接口、托盘与设备信息采集                            |
| [src/preview](src/preview)                                    | 离屏界面渲染、交互检查与页面截图测试                        |
| [tests](tests)                                                | 进程级启动自检和跨模块回归测试                           |
| [assets](assets)                                              | 图标、语言包、导航清单和版本日志                          |
| [build.rs](build.rs)                                          | Slint 界面、词典、关于页图片、Windows 资源与 MSVC 主线程栈配置 |
| [src/bin/package](src/bin/package) 和 [.github](.github)       | 本地打包、产物校验与正式发布                            |
| [LICENSE.md](LICENSE.md)                                      | 项目许可与使用范围                                 |

<details>
<summary>展开完整源码目录</summary>

```text
CasureaTools/
├── .github/
│   ├── actions/
│   │   ├── build/
│   │   │   └── action.yml                  Windows 检查、缓存与分架构打包
│   │   └── publish/
│   │       ├── action.yml                  发布入口
│   │       ├── publish.cjs                 校验产物并发布版本
│   │       └── publish.test.cjs            发布流程模拟测试
│   └── workflows/
│       ├── ci.yml                          默认分支检查与缓存预热
│       └── release.yml                     正式标签工作流
├── assets/
│   ├── about/
│   │   └── changelog.md                    关于页版本日志
│   ├── i18n/
│   │   ├── en-US.toml                      英文词典
│   │   ├── zh-CN.toml                      默认简体中文词典
│   │   └── zh-TW.toml                      繁体中文词典
│   ├── icons/
│   │   ├── app-mark.png                    窗口图标与关于页标志
│   │   └── app.ico                         Windows 应用图标
│   └── navigation.toml                     页面、图标与导航顺序
├── src/
│   ├── app/
│   │   ├── geometry.rs                     窗口位置、缩放与多屏恢复
│   │   ├── hotkeys.rs                      全局快捷键录制、同步与注册
│   │   ├── mod.rs                          应用入口、状态与后台刷新
│   │   ├── navigation.rs                   页面注册与搜索索引
│   │   ├── preferences.rs                  偏好保存、语言切换与重置
│   │   ├── tests.rs                        日志偏好、安装回调与托盘回归
│   │   ├── theme.rs                        原生窗口主题与 Windows 主题兼容
│   │   ├── tray.rs                         托盘状态、菜单与退出流程
│   │   └── window.rs                       窗口事件、位置保存与通知
│   ├── bin/
│   │   └── package/
│   │       ├── archive.rs                  ZIP 写入
│   │       ├── main.rs                     编译、打包与启动自检
│   │       └── pe.rs                       可执行文件、版本与依赖检查
│   ├── pages/
│   │   ├── about/
│   │   │   ├── content.slint               关于页只读 Markdown 数据
│   │   │   ├── mod.rs                      扩展配置、内嵌图片与链接跳转
│   │   │   └── page.slint                  关于页
│   │   ├── home/
│   │   │   ├── model.rs                    硬件行模型与复制规则
│   │   │   └── page.slint                  首页布局与交互
│   │   └── settings/
│   │       └── page.slint                  设置页
│   ├── platform/
│   │   ├── windows/
│   │   │   ├── devices/
│   │   │   │   └── storage.rs              存储设备信息
│   │   │   ├── capture.rs                  桌面快照、显示器与浮层配置
│   │   │   ├── chipset.rs                  芯片组识别与 PCI 标识映射
│   │   │   ├── devices.rs                  设备枚举与筛选
│   │   │   ├── file_access.rs              受限文件访问、目录枚举与私钥 ACL
│   │   │   ├── firmware.rs                 固件与内存信息
│   │   │   ├── fonts.rs                    系统字体集合与字体回退注册
│   │   │   ├── graphics.rs                 显卡与显示器信息
│   │   │   ├── hotkey.rs                   全局快捷键消息线程与注册
│   │   │   ├── launch.rs                   固定系统目标启动与错误分类
│   │   │   ├── mod.rs                      Windows 采集入口
│   │   │   ├── network.rs                  网卡单播地址枚举与过滤
│   │   │   ├── ports.rs                    端口与连接表、服务信息与归属校验
│   │   │   ├── window.rs                   最大化启动与窗口位置恢复
│   │   │   └── window_info.rs              窗口拖选、高亮与信息采集
│   │   ├── capture.rs                      捕获模型、坐标换算与边界校验
│   │   ├── file_access.rs                  文件访问与私有权限的平台占位
│   │   ├── hotkey.rs                       快捷键数据模型、解析与显示
│   │   ├── launch.rs                       系统目标启动错误类型与平台占位
│   │   ├── mod.rs                          平台模块入口
│   │   ├── network.rs                      本机网络地址类型与平台占位
│   │   ├── pinyin.rs                       系统拼音转换
│   │   ├── system_info.rs                  设备信息汇总与格式化
│   │   └── tray.rs                         系统托盘图标、事件与菜单配置
│   ├── preview/                            离屏界面与交互测试
│   │   ├── about.rs                        Markdown 内容与布局检查
│   │   ├── api.rs                          API 发送、保存与布局检查
│   │   ├── color_picker.rs                 取色浮层与快捷键交互检查
│   │   ├── connections.rs                  连接刷新、多选与列宽检查
│   │   ├── exif.rs                         图片 EXIF 处理与布局检查
│   │   ├── file_share.rs                   文件共享页面状态与清理
│   │   ├── gzip_lorem.rs                   GZip、乱数假文与多主题布局检查
│   │   ├── helpers.rs                      离屏窗口与输入辅助
│   │   ├── images.rs                       图片批处理与布局检查
│   │   ├── jwt.rs                          JWT 编解码与布局检查
│   │   ├── layout.rs                       页面布局与过渡检查
│   │   ├── lifecycle.rs                    图片、二维码与 Markdown 失败日志
│   │   ├── markdown.rs                     Markdown 预览与编辑检查
│   │   ├── mod.rs                          离屏测试入口与主流程
│   │   ├── motion.rs                       侧栏、控件与托盘过渡检查
│   │   ├── network.rs                      网络工具与结果列表检查
│   │   ├── promotion.rs                    宣传图生成
│   │   ├── qr_code.rs                      二维码生成、识别与布局检查
│   │   ├── quick_launch.rs                 系统快捷入口搜索、启动与布局检查
│   │   ├── radix.rs                        进制转换与复制检查
│   │   ├── regex.rs                        正则匹配与布局检查
│   │   ├── scroll.rs                       双栏滚动与行号对齐
│   │   ├── sidebar.rs                      侧栏宽度与下拉框动画检查
│   │   ├── ssh.rs                          SSH 生成、偏好与布局检查
│   │   ├── strings.rs                      字符串统计与分布检查
│   │   ├── structured.rs                   结构化数据转换与错误定位检查
│   │   ├── subnet.rs                       子网计算与复制检查
│   │   ├── tools.rs                        工具页渲染与交互检查
│   │   ├── tray.rs                         托盘菜单与键盘交互检查
│   │   └── units.rs                        单位换算交互与布局检查
│   ├── services/
│   │   ├── config/
│   │   │   ├── file_share.rs               共享引用、上传策略与 CIDR 校验
│   │   │   ├── mod.rs                      主配置、窗口托盘设置与加载恢复
│   │   │   ├── tests.rs                    配置迁移、字段回退与版本保护
│   │   │   └── tools.rs                    工具偏好、默认值与字段校验
│   │   ├── log/
│   │   │   ├── panic/
│   │   │   │   └── tests.rs                异常隔离、回退与轮转回归
│   │   │   └── panic.rs                    异常落盘、任务关联与语言快照
│   │   ├── markdown/
│   │   │   ├── html/
│   │   │   │   ├── image.rs                图片块与尺寸约束解析
│   │   │   │   ├── mod.rs                  HTML 入口、行内动作与空白行保护
│   │   │   │   ├── parse.rs                HTML 树解析与容器栈
│   │   │   │   └── render.rs               块渲染、内联流判断与列表详情
│   │   │   ├── parser/
│   │   │   │   ├── inline.rs               行内样式、链接与转义标记
│   │   │   │   ├── model.rs                块类型、专属数据与显示模型
│   │   │   │   ├── render.rs               Markdown、HTML 与表格块渲染
│   │   │   │   └── tests.rs                解析、容器与状态回归
│   │   │   ├── ansi.rs                     ANSI SGR 解析与静态样式
│   │   │   ├── mod.rs                      Markdown 解析入口
│   │   │   ├── parser.rs                   解析入口、论坛容器与源码范围
│   │   │   └── table.rs                    表格单元格解析与源码保留
│   │   ├── capture.rs                      捕获快照所有权与单活动约束
│   │   ├── cidr.rs                         IPv4／IPv6 CIDR 解析与匹配
│   │   ├── encoding.rs                     字符编解码与错误定位
│   │   ├── file_share_store.rs             共享存储、策略、备份与版本保护
│   │   ├── hotkeys.rs                      快捷键动作、注册与旧绑定保留
│   │   ├── instance.rs                     单实例与窗口唤起
│   │   ├── jobs.rs                         后台任务调度与取消
│   │   ├── locale.rs                       词典加载、校验与逐项回退
│   │   ├── log.rs                          诊断日志
│   │   ├── mod.rs                          服务模块入口
│   │   ├── path_service.rs                 便携目录与路径检查
│   │   └── search.rs                       搜索匹配与排序
│   ├── tools/
│   │   ├── codec/
│   │   │   ├── base64_image/
│   │   │   │   ├── mod.rs                  Base64 图片编解码、预览与保存
│   │   │   │   └── page.slint              Base64 图片页面
│   │   │   ├── base64_text/
│   │   │   │   └── mod.rs                  Base64 文本编解码
│   │   │   ├── gzip/
│   │   │   │   ├── codec.rs                GZip、Base64 与字符编解码
│   │   │   │   ├── mod.rs                  GZip 后台任务与包内自检
│   │   │   │   ├── page.slint              文本 GZip 页面
│   │   │   │   └── tests.rs                压缩完整性、编码与限额测试
│   │   │   ├── html/
│   │   │   │   └── mod.rs                  HTML 实体编解码
│   │   │   ├── jwt/
│   │   │   │   ├── mod.rs                  JWT 解码、重编码与时间声明
│   │   │   │   ├── page.slint              JWT 解析器页面
│   │   │   │   └── parse.rs                JWT 分段与 Base64URL 编解码
│   │   │   ├── url/
│   │   │   │   └── mod.rs                  URL、组件与表单编解码
│   │   │   └── mod.rs                      编解码工具注册
│   │   ├── convert/
│   │   │   ├── cron/
│   │   │   │   ├── mod.rs                  Cron 校验与触发预览
│   │   │   │   ├── page.slint              Cron 表达式页面
│   │   │   │   └── schedule.rs             Cron 方言、字段规则与调度计算
│   │   │   ├── radix/
│   │   │   │   ├── mod.rs                  2–36 进制大整数转换
│   │   │   │   └── page.slint              进制转换页面
│   │   │   ├── structured_data/
│   │   │   │   ├── json.rs                 JSON 解析、序列化与重复键检查
│   │   │   │   ├── mod.rs                  结构化数据转换、校验与格式化
│   │   │   │   ├── model.rs                数据模型、格式枚举与限制
│   │   │   │   ├── tests.rs                三格式转换与错误定位测试
│   │   │   │   ├── toml_doc.rs             TOML 解析、序列化与日期处理
│   │   │   │   └── yaml.rs                 YAML 解析、序列化与格式化
│   │   │   ├── timestamp/
│   │   │   │   ├── mod.rs                  时间戳、日期与时区转换
│   │   │   │   └── page.slint              Unix 时间戳页面
│   │   │   ├── units/
│   │   │   │   ├── convert.rs              精确换算、单位矩阵与关系文本
│   │   │   │   ├── mod.rs                  单位换算与结果呈现
│   │   │   │   └── page.slint              单位换算页面
│   │   │   ├── mod.rs                      转换工具注册
│   │   │   └── results.slint               转换结果共用布局
│   │   ├── editor/
│   │   │   ├── edit.rs                     文本切片、拼接与编辑范围
│   │   │   ├── find.rs                     查找与循环定位
│   │   │   ├── highlight.rs                键名识别与行内高亮
│   │   │   ├── lines.rs                    行模型、窗口编辑与行号
│   │   │   ├── mod.rs                      编辑器回调与文件导入导出
│   │   │   └── tests.rs                    编辑、查找与行模型回归
│   │   ├── generate/
│   │   │   ├── hash/
│   │   │   │   ├── digest.rs               哈希、HMAC 计算与结果校验
│   │   │   │   ├── mod.rs                  文本与多文件哈希
│   │   │   │   └── page.slint              哈希散列页面
│   │   │   ├── lorem/
│   │   │   │   ├── mod.rs                  随机假文、数量校验与自检
│   │   │   │   └── page.slint              乱数假文页面
│   │   │   ├── password/
│   │   │   │   ├── mod.rs                  随机密码生成与规则检查
│   │   │   │   └── page.slint              密码生成页面
│   │   │   ├── ssh_key/
│   │   │   │   ├── core/
│   │   │   │   │   └── tests.rs            取消、熵源与 OpenSSH 兼容测试
│   │   │   │   ├── archive.rs              公私钥 ZIP 打包与读取验证
│   │   │   │   ├── core.rs                 SSH 密钥算法与口令加密
│   │   │   │   ├── files.rs                私钥权限与同名文件导出
│   │   │   │   ├── mod.rs                  SSH 后台任务与会话管理
│   │   │   │   └── page.slint              SSH 密钥页面
│   │   │   ├── uuid/
│   │   │   │   ├── mod.rs                  v4、v5 与 v7 UUID 生成
│   │   │   │   └── page.slint              UUID 生成页面
│   │   │   ├── mod.rs                      生成工具注册与数量校验
│   │   │   └── results.slint               生成结果共用布局
│   │   ├── image/
│   │   │   ├── color_picker/
│   │   │   │   ├── color.rs                颜色转换、HEX 解析与色盘生成
│   │   │   │   ├── mod.rs                  颜色选择器与取色浮层
│   │   │   │   ├── overlay.slint           屏幕取色浮层
│   │   │   │   └── page.slint              颜色选择器页面
│   │   │   ├── compress/
│   │   │   │   └── page.slint              图片压缩页面
│   │   │   ├── convert/
│   │   │   │   └── page.slint              图片格式转换页面
│   │   │   ├── exif/
│   │   │   │   ├── meta/
│   │   │   │   │   ├── exif.rs             EXIF 标签解析与字段提取
│   │   │   │   │   ├── gif.rs              GIF 扩展块扫描
│   │   │   │   │   ├── ico.rs              ICO 目录与 PNG 图层扫描
│   │   │   │   │   ├── jpeg.rs             JPEG 段扫描与应用段列举
│   │   │   │   │   ├── mod.rs              元数据模型、清除与重编码校验
│   │   │   │   │   ├── other.rs            BMP、TIFF、TGA、QOI 元数据发现
│   │   │   │   │   ├── png.rs              PNG 块扫描与文本块解析
│   │   │   │   │   ├── tests.rs            元数据发现、清除与限额回归
│   │   │   │   │   └── webp.rs             WebP 块扫描与容器层移除
│   │   │   │   ├── fixtures.rs             测试图片与 EXIF 夹具
│   │   │   │   ├── mod.rs                  图片 EXIF 加载、处理与保存
│   │   │   │   └── page.slint              图片 EXIF 页面
│   │   │   ├── qr_code/
│   │   │   │   ├── mod.rs                  二维码生成与识别
│   │   │   │   ├── page.slint              二维码页面
│   │   │   │   └── qr.rs                   二维码编码、PNG 渲染与识别
│   │   │   ├── codec.rs                    图片编解码、缩放与 ICO 图层
│   │   │   ├── codec_tests.rs              图片格式、透明度与边界回归
│   │   │   ├── files.rs                    目录展开、队列限制与避重保存
│   │   │   ├── helpers.rs                  图片大小、预览与像素转换辅助
│   │   │   ├── mod.rs                      图片队列、回调与文件选择
│   │   │   ├── page.slint                  共用队列、预览与参数布局
│   │   │   ├── preferences.rs              偏好同步、校验与包内自检
│   │   │   ├── present.rs                  队列呈现与预览缩略图
│   │   │   └── process.rs                  参数解析、批处理与图层提取
│   │   ├── network/
│   │   │   ├── api/
│   │   │   │   ├── actions.rs              请求发送、取消与保存
│   │   │   │   ├── assemble.rs             参数、请求头、鉴权与正文组装
│   │   │   │   ├── check.rs                API 协议与存储自检
│   │   │   │   ├── edit.rs                 会话草稿、参数与设置编辑
│   │   │   │   ├── mod.rs                  API 会话、取消与事件日志
│   │   │   │   ├── model.rs                文件夹、已保存请求与响应
│   │   │   │   ├── page.slint              API 工作台页面
│   │   │   │   ├── store.rs                单文件工作区、校验与原子备份
│   │   │   │   ├── transport.rs            HTTP、重定向、解压与取消
│   │   │   │   ├── view.rs                 文件夹树、请求字段与响应视图
│   │   │   │   └── workspace.rs            工作区、显式保存与复制删除
│   │   │   ├── asn_cidr/
│   │   │   │   ├── mod.rs                  路由查询、导入与导出
│   │   │   │   ├── page.slint              ASN CIDR 获取页面
│   │   │   │   ├── ripe.rs                 RIPEstat 查询与响应解析
│   │   │   │   ├── routes.rs               路由解析、统计与网段合并
│   │   │   │   └── tests.rs                路由解析与分组测试
│   │   │   ├── connections/
│   │   │   │   ├── mod.rs                  连接刷新、清空与结束进程
│   │   │   │   ├── page.slint              连接状态页面与刷新控制
│   │   │   │   └── rows.rs                 连接行模型与字段格式化
│   │   │   ├── file_share/
│   │   │   │   ├── server/
│   │   │   │   │   ├── handlers/
│   │   │   │   │   │   ├── mod.rs          路由、路径解析与错误收尾
│   │   │   │   │   │   ├── page.rs         页面加载、文本预览与内存响应
│   │   │   │   │   │   ├── stream.rs       资源响应、流式传输与取消守卫
│   │   │   │   │   │   └── upload.rs       受控上传与磁盘空间检查
│   │   │   │   │   ├── view/
│   │   │   │   │   │   ├── assets.rs       静态资源与内容指纹
│   │   │   │   │   │   ├── directory.rs    目录列表、排序与分页
│   │   │   │   │   │   ├── file-share.css  共享网页样式
│   │   │   │   │   │   ├── file-share.js   共享网页交互脚本
│   │   │   │   │   │   ├── mod.rs          页面入口与预览类型
│   │   │   │   │   │   └── preview.rs      文本、媒体与不支持预览页面
│   │   │   │   │   ├── buffer.rs           流式传输缓冲池
│   │   │   │   │   ├── http.rs             请求解析、连接复用与日志采集
│   │   │   │   │   ├── mod.rs              模块入口与服务器状态
│   │   │   │   │   ├── network.rs          双栈监听、端口绑定与网卡枚举
│   │   │   │   │   └── tests.rs            服务器、HTTP 与日志回归
│   │   │   │   ├── activity.rs             活动传输、访客与有界历史
│   │   │   │   ├── endpoint.slint          共享地址与端点组件
│   │   │   │   ├── log_detail.slint        请求日志详情与筛选组件
│   │   │   │   ├── mod.rs                  共享会话、配置回滚与启停
│   │   │   │   ├── model.rs                来源准入、共享视图与传输状态
│   │   │   │   ├── model.slint             共享页数据结构与状态
│   │   │   │   ├── page.slint              共享配置、传输与日志页面
│   │   │   │   ├── path.rs                 受限打开、组件校验与目录枚举
│   │   │   │   ├── request_log.rs          请求日志、内存队列与按天轮转
│   │   │   │   ├── tests.rs                共享会话、编辑与持久化回归
│   │   │   │   └── view.rs                 共享模型、日志过滤与 URL 解码
│   │   │   ├── open_port/
│   │   │   │   ├── mod.rs                  端口检测与任务状态
│   │   │   │   ├── page.slint              端口检测页面
│   │   │   │   ├── remote.rs               远程目标解析与扫描
│   │   │   │   └── service.rs              服务识别与端口说明
│   │   │   ├── proxy_check/
│   │   │   │   ├── check.rs                代理可用性检测与失败原因
│   │   │   │   ├── config.rs               代理配置解析
│   │   │   │   ├── mod.rs                  代理检测任务与有效结果统计
│   │   │   │   └── page.slint              代理检测页面
│   │   │   ├── subnet/
│   │   │   │   ├── calc.rs                 IPv4／IPv6 子网计算与地址分类
│   │   │   │   ├── mod.rs                  子网计算与结果呈现
│   │   │   │   └── page.slint              子网计算器页面
│   │   │   ├── checks.rs                   网络失败日志与 API 对话框回归
│   │   │   ├── confirm.slint               端口与连接共用的结束进程确认框
│   │   │   ├── mod.rs                      网络工具注册
│   │   │   ├── results.rs                  结果排序、查找、选择与复制导出
│   │   │   └── results.slint               共用结果表、多选与右键菜单
│   │   ├── system/
│   │   │   ├── quick_launch/
│   │   │   │   ├── catalog.rs              系统快捷入口目录、固定目标与搜索匹配
│   │   │   │   ├── mod.rs                  快捷入口呈现、启动与状态反馈
│   │   │   │   └── page.slint              系统快捷入口页面
│   │   │   ├── window_info/
│   │   │   │   ├── mod.rs                  窗口选取、刷新与状态展示
│   │   │   │   └── page.slint              窗口检视页面
│   │   │   └── mod.rs                      系统工具注册
│   │   ├── text/
│   │   │   ├── diff/
│   │   │   │   ├── compare.rs              行级与行内文本差异计算
│   │   │   │   ├── mod.rs                  文本对比交互与任务调度
│   │   │   │   └── page.slint              文本对比页面
│   │   │   ├── markdown/
│   │   │   │   ├── edit.rs                 Markdown 语法与任务编辑
│   │   │   │   ├── export.rs               Markdown 导入与图片目录导出
│   │   │   │   ├── images.rs               图片缓存、远程抓取与本地读取
│   │   │   │   ├── inline.slint            行内文本与 ANSI 行组件
│   │   │   │   ├── mod.rs                  会话、预览任务与编辑回调
│   │   │   │   ├── model.slint             Markdown 编辑模型与状态
│   │   │   │   ├── page.slint              Markdown 页面、工具栏与菜单
│   │   │   │   ├── prepare.rs              预览块、表格与图片准备
│   │   │   │   ├── preview.slint           预览块与右键菜单组件
│   │   │   │   ├── svg.rs                  静态 SVG 识别与解码
│   │   │   │   ├── table.slint             表格单元格与行组件
│   │   │   │   └── tests.rs                图片、表格与任务回归
│   │   │   ├── regex/
│   │   │   │   ├── engine.rs               正则匹配、标志、位置与限额
│   │   │   │   ├── mod.rs                  正则任务调度与结果呈现
│   │   │   │   └── page.slint              正则测试器页面
│   │   │   ├── strings/
│   │   │   │   ├── core/
│   │   │   │   │   └── tests.rs            字素、选区与换行边界测试
│   │   │   │   ├── core.rs                 Unicode 转换、排序与统计
│   │   │   │   ├── mod.rs                  后台预览、统计与分布交付
│   │   │   │   └── page.slint              字符串处理页面
│   │   │   └── mod.rs                      文本工具注册
│   │   ├── editor_history.rs               编辑事务与撤销历史
│   │   ├── mod.rs                          工具注册、文件读写与拖放分发
│   │   └── transform.rs                    双栏转换与编解码
│   ├── ui/
│   │   ├── app.slint                       主窗口与页面切换
│   │   ├── controls.slint                  共用控件
│   │   ├── editor.slint                    文本编辑器、行号与查找栏
│   │   ├── hotkey.slint                    快捷键显示与录制入口
│   │   ├── icons.slint                     系统图标与二维码路径图标
│   │   ├── markdown.slint                  Markdown 模型、代码块与只读排版
│   │   ├── markdown_commands.slint         Markdown 右键命令与文案
│   │   ├── models.slint                    界面数据类型
│   │   ├── safe_triangle.slint             菜单安全三角与悬停判定
│   │   ├── scroll.slint                    窄滚动条与虚拟化滚动容器
│   │   ├── search.slint                    搜索浮层
│   │   ├── sidebar.slint                   侧边栏
│   │   ├── theme.slint                     主题色、动效与翻译绑定
│   │   ├── toolkit.slint                   工具页标题栏与双栏布局
│   │   ├── transform.slint                 双栏转换页面
│   │   └── tray_menu.slint                 自绘托盘菜单与主题同步
│   ├── lib.rs                              共用桌面程序库
│   ├── main.rs                             桌面程序入口
│   ├── product.rs                          产品名称
│   └── version.rs                          正式版本号校验
├── tests/
│   └── startup.rs                          Windows 主线程启动回归
├── build.rs                                编译界面与资源，配置主线程栈
├── Cargo.lock                              依赖版本锁定
├── Cargo.toml                              工程定义和依赖
├── LICENSE.md                              项目许可与使用范围
├── preview.png                             项目预览图
├── README.md                               使用和开发说明
└── rust-toolchain.toml                     Rust 工具链与组件
```

</details>

## 许可

本项目采用 [MIT License](LICENSE.md)
