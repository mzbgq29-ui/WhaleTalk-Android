# Windows 源码构建与 GitHub 云编译

Windows 桌面端独立放在 `desktop/` Workspace，不在仓库根目录放 `Cargo.toml`，也不共享 Android 的 `native/rust/Cargo.lock`。桌面后端是 Rust 1.85.1 + Tauri v2，界面是 `desktop/ui/` 的 React/TypeScript/Vite 液态玻璃层。

## 本地前端预览

```powershell
cd desktop/ui
npm ci
npm run typecheck
npm run dev
```

浏览器打开 `http://localhost:1420`。没有 Tauri 宿主时使用 Mock Adapter；演示数据不会写入 Windows 配置，也不会登录 QQ。生产资源由 `npm run build` 输出到 `desktop/ui/dist`，Tauri 的 `generate_context!()` 会读取该目录。

## 本地 Rust 检查

安装 Rust `1.85.1`、`rustfmt`、`clippy`、Node 22、Python 3.13 和 WebView2 开发环境，然后执行：

```powershell
cargo fmt --manifest-path desktop/Cargo.toml --all -- --check
cargo metadata --manifest-path desktop/Cargo.toml --locked --format-version 1
cargo clippy --manifest-path desktop/Cargo.toml --locked --workspace --all-targets -- -D warnings
cargo test --manifest-path desktop/Cargo.toml --locked --workspace
cargo build --manifest-path desktop/Cargo.toml --locked --bin whaletalk-desktop
```

`build_windows_runtime.py --check-lock` 是离线锁文件检查；`--mode bootstrap` 只生成联调包，待所有来源填入正式 URL、字节数和 SHA-256 后，`--mode bundled` 才会生成可离线启动的完整运行层。

## GitHub Actions

- **Windows Desktop CI**：修改 `desktop/`、Windows 运行层或工作流后自动触发，也可手动运行。它先执行 `npm ci`、`npm run typecheck`、`npm run build`，再执行 Rust fmt、锁文件 metadata、clippy、test 和 Windows 可执行文件链接检查，最后校验运行层锁和 Python 契约测试。
- **Release Windows**：手动运行时可填写 `checkout_ref`、`release_tag` 和 `runtime_mode`。`release_tag` 留空只上传 setup、portable 和 SHA-256 预览 Artifact；填写 `v1.9.7` 后会把三个 Windows 文件附加到同标签 Release。
- `runtime_mode=bootstrap` 是默认值，适合验收桌面壳和打包结构。选择 `bundled` 时，当前仓库待核验锁会让构建失败；可提供完整 `runtime_lock_url` 与对应 `runtime_lock_sha256`，工作流会先校验锁文件，再拒绝 pending 来源。

打 Tag 发版：

```powershell
git tag v1.9.7
git push origin v1.9.7
```

Tag 会并行触发 Android `Release APK` 和 Windows `Release Windows`。Windows 流水线用 `gh release view` 查找同名 Release；不存在时创建，存在时只用 `gh release upload --clobber` 附加 Windows 文件。

## `runtime/windows-sources.lock.json` 规范

每个组件必须有固定版本、单文件名、归档类型、目标目录、期望文件路径和 `verification` 状态。正式 `bundled` 源必须使用无凭据 HTTPS URL、非零 `bytes`、64 位小写 SHA-256，并记录上游来源；`null`、可变 `latest` 地址和合成摘要不能用于 bundled。升级时在隔离缓存中测量字节数和摘要，检查解包路径及许可，再更新锁文件与测试，最后在 Windows Runner 运行 `--check-lock` 和 bundled 构建。

不要把下载缓存、运行层、QQ 登录数据或个人备份提交到 Git。Android 专用目录和工作流保持不变。
