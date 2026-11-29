# Rust 迁移验证版

`1.9.3-rust.1` 把自研的文件与图像内核编译为 Android 原生库
`libwhaletalk_core.so`，由现有 Android 应用直接调用。PRoot、Ubuntu、Linux QQ、
SnowLuma 与 AstrBot 的运行链路、数据位置和用户功能保持兼容。

## 本批迁移范围

| 模块 | Rust 执行的工作 | Android/Kotlin 保留的工作 |
| --- | --- | --- |
| 本机与可移植备份 | 目录遍历、文件元数据、流式 SHA-256、目录复制 | 备份清单、旧格式兼容、空间策略、事务提交与回滚 |
| 运行环境安装 | gzip/tar 流式解包、链接与路径校验、文件权限和时间 | APK 资源定位、安装状态、进度文字、安装后运行验证 |
| QQ 登录画面 | RAW 像素转换、二维码区域定位、裁剪缩放与内容指纹 | 本机连接与 Android Bitmap、ZXing 库的二维码解码 |
| 日志展示 | 从文件末尾分块定位并读取完整行 | 凭据脱敏、日志写入、轮转与导出 |

界面、通知、Android 权限、前台服务、WebView 和进程生命周期仍使用平台接口。
第三方 QQ/AstrBot、Python 插件与 PRoot 不属于本批改写的源码。

## 调用与取消

文件和解包按完整任务跨 JNI，不为每个文件创建一次 Kotlin/native 往返。
图像按完整画面或有界矩形批次处理。Rust 使用任务注册表和原子取消标记，
协程取消可在 native 循环运行期间到达，文件操作逐块检查取消。
注册表使用整数 ID，不把 Rust 裸指针交给 JVM。JNI 边界捕获 Rust panic 并传播
Java 异常；APK 必须携带匹配的原生库，缺失时明确失败。

生产资源包通过未压缩 APK asset 的文件描述符、起始偏移和长度直接读取，
不为迁移额外复制整个 Ubuntu 镜像。面向测试/流输入的兼容入口使用临时文件，
结束或异常时清理临时文件。

## GitHub 云编译

本项目的 Rust 迁移构建与验收在 GitHub Actions 执行：

1. `Source checks` 检查并测试 Rust，生成主机 JNI 库，交叉编译 Android
   ARM64/x86_64，再执行现有 Kotlin/应用单元测试。
2. 同一工作流生成基础测试 APK，在 Android x86_64 模拟器中实际加载 JNI，
   检查新内核与既有备份格式兼容。
3. `Release APK` 选择迁移分支构建，`release_tag` 留空，生成签名的完整 ARM64
   验证 APK；复用已有完整运行资源，PRoot 原生库与新 Rust 库一同打包。

编译输入包含固定 Rust/NDK 工具链与提交的 `native/rust/Cargo.lock`。
构建产物保留 Rust 库哈希、ELF ABI/页对齐检查和依赖材料。首次引入 Rust 时，
先在云端解析依赖锁文件，取回审阅并提交后，正式验证构建使用该锁文件。

这些检查能验证代码、JNI 接入、归档兼容与 APK 打包；不能证明真机上一定更快。
流畅度、首次安装时间、备份耗时、峰值内存和耗电需要在同一手机、相同数据及
相同运行条件下与前一版本比较。
