# SM5 SpiderMonkey Prebuilt Release Verification Witness

日期：2026-12-18  
范围：#57 / FTR-FRM-010 发布校验链收束（六端真机实测仍暂缓）

## CI 接线

- Workflow：`.github/workflows/cavetto-cross-platform-runtime.yml`
- 触发：`pull_request`、`push` 到 `main`（相关路径变更）以及 `workflow_dispatch`
- 作业：`linux-xvfb-and-web-chrome`（名称 `gate1-linux-xvfb-and-web-chrome`）
- 步骤：`Verify SpiderMonkey prebuilt release manifest`
- 命令：`python3 tools/verify_mozjs_prebuilt.py --remote`
- 环境变量：`GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}`

因此发布 manifest 校验已进入跨平台运行时主 CI 的 Linux 门禁，PR 与 main 推送都会执行；远程校验会比较 `tools/mozjs_prebuilt_manifest.json` 与 GitHub release 资产摘要。

## 本地验证

执行：

```text
python3 -m unittest tools.tests.test_verify_mozjs_prebuilt -v
```

结果：12 tests OK，覆盖：
- manifest schema、六个目标与固定摘要检查；
- 非法摘要、不安全资产名、重复资产、HTTP URL、release URL 不匹配拒绝；
- CLI manifest-only 成功路径；
- 缺失归档时报告失败；
- 摘要不匹配/篡改归档检测；
- 下载缺失归档、跳过已验证归档、拒绝下载摘要不匹配与已有文件不匹配；
- 远程 manifest 摘要漂移检测。

## 备注

- 远程 CI 运行结果以 GitHub Actions 实际 run 记录为准；本证据不把 pending/in_progress 运行记为通过。
- 六端真机实测和物理设备验证仍未完成，因此 `FTR-FRM-010` 的 verification 仍保持 `partial`。
