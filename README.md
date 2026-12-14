# Casurea Tools

Casurea Tools 是一款使用 Rust 和 Slint 开发的便携桌面工具箱。配置和数据保存在程序目录，迁移时可以整个文件夹一起带走

[快速开始](#快速开始) · [使用说明](#使用说明) · [本地开发](#本地开发) · [项目结构](#项目结构)

## 快速开始

### 选择压缩包

当前提供 **Windows x64** 构建。三种压缩包的功能相同，区别在于目录结构和运行库的打包方式

| 文件名后缀                  | 内容                           | 适用场景                 |
|------------------------|------------------------------|----------------------|
| `static-single.zip`    | 单个可执行文件，静态链接运行库              | 只想带一个 EXE 时选这个       |
| `static-portable.zip`  | 静态链接的主程序和 `data/locales/` 目录 | 解压后直接添加语言包           |
| `dynamic-portable.zip` | 主程序、语言包目录和 VC 运行库 DLL        | 需要动态链接版本时使用，保留随包 DLL |

### 启动与迁移

将压缩包完整解压到有写入权限的文件夹，运行 `CasureaTools.exe`。首次启动时会在同目录创建 `config.toml` 和 `data/`。同一目录重复启动会唤起已有窗口

升级时先退出程序，保留 `config.toml` 与 `data/`，再解压新版程序文件

## 使用说明

### 快捷搜索

按 `Ctrl + K` 打开搜索框，输入名称、中文拼音或首字母。例如输入 `设置`、`shezhi` 或 `sz` 都能找到设置页

用 `↑` 和 `↓` 选择结果，按 `Enter` 打开，按 `Esc` 关闭搜索框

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

程序优先采用外置译文，缺少的词条依次查找同语言的内置词典和默认简体中文词典。已翻译的词条需保留原有占位符。同一语言有多个外置文件时，程序会提示冲突并停用这一组覆盖

## 本地开发

### 准备环境并运行

在 Windows x64 上安装 Rust MSVC 工具链、Visual Studio C++ x64 构建工具和 Windows SDK。Rust 版本与组件见 [rust-toolchain.toml](rust-toolchain.toml)，发布脚本的模拟测试还需要 Node.js

在项目根目录运行桌面程序

```powershell
cargo run --locked --bin CasureaTools
```

### 导航与语言资源

侧栏和搜索共用[页面清单](assets/navigation.toml)。搜索索引读取已加载的各语言名称，通过 Windows 自带的 ICU 生成中文全拼和首字母。系统缺少转换接口时仍可按原文搜索

构建时自动扫描 [assets/i18n](assets/i18n) 中的 TOML 文件。新增内置语言只需添加词典并重新构建，所有内置词典中仅一份在 `[meta]` 声明 `default = true`

### 检查与测试

```powershell
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test .github/actions/publish/publish.test.cjs
```

### 打包与发布

```powershell
cargo run --locked --bin package -- local
```

打包工具检查可执行文件的架构、GUI 子系统、版本资源和运行库依赖，逐包解压并运行 `--self-check`。全部通过后将 ZIP、`manifest.json` 和 `SHA256SUMS` 写入 `dist/`

GitHub Actions 仅在推送正式版本标签时启动发布流程。标签采用 `年.月.日.序号` 格式，可带 `v` 或 `V` 前缀，例如 `v2026.12.14.1`

## 项目结构

| 目录                                                      | 职责                |
|---------------------------------------------------------|-------------------|
| [src/app](src/app)                                      | 窗口位置与页面导航         |
| [src/pages](src/pages) 和 [src/ui](src/ui)               | 各页面、公共控件、布局和主题    |
| [src/services](src/services)                            | 配置、语言、搜索、日志与单实例管理 |
| [src/platform](src/platform)                            | 系统接口与设备信息采集       |
| [assets](assets)                                        | 图标、语言包、导航清单和版本日志  |
| [src/bin/package](src/bin/package) 和 [.github](.github) | 本地打包、产物校验与正式发布    |

<details>
<summary>展开完整源码目录</summary>

```text
CasureaTools/
├── .github/
│   ├── actions/
│   │   ├── build/action.yml        Windows 构建、检查和打包
│   │   └── publish/
│   │       ├── action.yml          发布入口
│   │       ├── publish.cjs         校验产物并发布正式版本
│   │       └── publish.test.cjs    发布流程模拟测试
│   └── workflows/release.yml       正式标签工作流
├── assets/
│   ├── about/changelog.md          关于页版本日志
│   ├── i18n/
│   │   ├── zh-CN.toml              默认简体中文词典
│   │   └── en-US.toml              英文词典
│   ├── icons/
│   │   ├── app.ico                 Windows 应用图标
│   │   └── app-mark.png            窗口图标和关于页标志
│   └── navigation.toml             可用页面、图标及导航顺序
├── src/
│   ├── main.rs                     桌面程序入口
│   ├── app.rs                      窗口生命周期、界面回调和后台任务
│   ├── app/
│   │   ├── geometry.rs             窗口位置、缩放和多屏恢复
│   │   └── navigation.rs           页面注册和搜索索引构建
│   ├── bin/package/
│   │   ├── main.rs                 编译、打包与解压启动自检
│   │   ├── archive.rs              ZIP 写入
│   │   └── pe.rs                   可执行文件、版本资源和依赖检查
│   ├── pages/
│   │   ├── home/
│   │   │   ├── model.rs            硬件行模型、复制规则和占位布局
│   │   │   └── page.slint          首页布局和交互
│   │   ├── settings/page.slint     设置页
│   │   └── about/page.slint        关于页
│   ├── platform/
│   │   ├── mod.rs                  平台模块入口
│   │   ├── pinyin.rs               系统拼音转换
│   │   ├── system_info.rs          设备信息汇总与格式化
│   │   └── windows/
│   │       ├── mod.rs              Windows 采集入口
│   │       ├── devices.rs          设备枚举与筛选
│   │       ├── devices/storage.rs  存储设备信息
│   │       ├── firmware.rs         固件与内存信息
│   │       ├── graphics.rs         显卡和显示器信息
│   │       └── window.rs           最大化启动与普通窗口位置保留
│   ├── services/
│   │   ├── mod.rs                  服务模块入口
│   │   ├── config.rs               偏好设置、配置校验和恢复
│   │   ├── instance.rs             单实例与窗口唤起
│   │   ├── locale.rs               词典加载、校验与逐项回退
│   │   ├── log.rs                  诊断日志
│   │   ├── path_service.rs         便携目录和路径检查
│   │   └── search.rs               搜索匹配与排序
│   ├── ui/
│   │   ├── app.slint               主窗口和页面切换
│   │   ├── controls.slint          共用控件
│   │   ├── icons.slint             系统图标字形
│   │   ├── models.slint            界面数据类型
│   │   ├── search.slint            搜索浮层
│   │   ├── sidebar.slint           侧边栏
│   │   └── theme.slint             主题色、动效时长和翻译绑定
│   ├── preview.rs                  离屏界面与交互测试
│   ├── product.rs                  产品名称
│   └── version.rs                  正式版本号校验
├── build.rs                        编译界面、嵌入词典和 Windows 资源
├── Cargo.toml                      工程定义和依赖
├── Cargo.lock                      依赖版本锁定
├── rust-toolchain.toml             Rust 工具链与组件
└── README.md                       使用和开发说明
```

</details>
