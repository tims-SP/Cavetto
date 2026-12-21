# Linux x86_64 本地安装候选 0344

2026-12-20 UTC，在 Debian 13 上构建。[隔离回执](isolation.json)记录两份成品摘要和驱动，运行时隐藏检出目录并断开网络。安装在一次性用户目录和独立 dpkg 根中完成。窗口用非特权用户、只读安装树运行。

- [安装后操作](installed/report.json)覆盖 Xvfb、xfwm4 与 XTEST。打开首页、阅读器、暂存板，选择位置并导出 193 字节文章。重启后从文件页找到它。便携版卸载和 dpkg 移除后逐次核对文件 SHA-256，内容不变。
- [嵌套 Wayland](installed/wayland/summary.json)另验启动、导出、连接中断后再启动及已有连接。X11 回退也单独运行。没有验证物理显示器或不同硬件驱动。
- 首次 0310 包的普通文档会被精简系统过滤。使用新清单检查旧包时会报 `Incomplete Debian payload`。应用相同的基础源码，补入 31b8009 的打包改动后重新构建，保留 `/usr/share/doc/cavetto/copyright` 并通过新门禁。原始 Release 可执行文件两次摘要均为 `73710ecadc59c629f283fd11eeabe21ea9b79239824a3972b12771058d8bfe5b`，安装后的摘要另查回执。

## 复现

使用 `dc39ba0` 的构建输入，取 `31b8009` 的 `platforms/linux/README.txt`、`tools/linux_desktop.py`、`tools/e2e/linux_packages.py`、`tools/tests/test_linux_desktop_packages.py`。工作区本地交付目录 `target/linux-desktop-0344/rebuild/` 包含去掉文档和历史基准结果的源码、上述四个文件的补丁、固定版本的 FFmpeg 源码与 miniaudio 头文件。[源码摘要](sources.sha256)对应应用补丁后已逐个比对的 850 份仓库构建文件及另外提供的上游材料。Linux 和 Web 均未对外发布。

新目录执行 `npm ci --offline --no-audit --no-fund`，复用离线 npm、Cargo、SpiderMonkey 和静态媒体库缓存。Rust 1.100.1、Node 24.24.0，`SOURCE_DATE_EPOCH=1797736210`，`CARGO_PROFILE_RELEASE_STRIP=symbols`，`CARGO_INCREMENTAL=0`。按 Linux 构建指南准备依赖后执行以下命令，按需为隔离驱动指定已安装测试工具前缀。

```sh
python3 tools/package_core.py linux --release --deb --out out-linux
(cd out-linux && sha256sum -c SHA256SUMS)
python3 tools/e2e/run-linux-isolated.py --packages out-linux --out install-check --wayland
```

未验证完全空缓存构建。此包早于阅读器、撤权和播放控件的后续修复。视频开发窗口的结果不计入安装后验收。仍须重新打包主分支候选、覆盖安装后内嵌播放与长期运行。
