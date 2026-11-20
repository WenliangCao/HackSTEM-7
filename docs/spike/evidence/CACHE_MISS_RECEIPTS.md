# 首次缓存未命中失败收据

这些是 2026-11-19 HackSTEM 原型 Builder 运行的原始输出摘录，保留运行/构建标识和失败顺序。它们证明当次流水线先报告缓存未命中、随后发现声明输出不存在并以 `build_script_failed` 结束；它们不单独证明缓存 miss 是代码根因。

## `bg_20f298d9.log`

- Run: `c06e8ed0-1905-4a33-9ac5-20bc4f4409a8`
- Build: `c52a967d-2f7e-4190-9d8d-d503afb2a7b7`
- 关键输出：

```text
[airbuild] running build script
[airbuild-cache] nsh-toolchain-rust1.100.0-cargo0.102.0-9-v1: miss.
Declared output was not produced: .nsh/out
[airbuild-cache] nsh-toolchain-rust1.100.0-cargo0.102.0-9-v1: nothing to save (no listed path exists).
[airbuild] cache: restored 0 of 1
...
✗ Build failed after 3s.
  Reason: The build script exited unsuccessfully.
  Error: build_script_failed
```

## `bg_429527de.log`

- Run: `00f5eeac-3576-41e6-95b7-a5b07a7b7d60`
- Build: `a0f08fe5-303b-46ab-8cf7-dc0fe8501a14`
- 关键输出：

```text
[airbuild] running build script
[airbuild-cache] nsh-toolchain-rust1.100.0-cargo0.102.0-9-v1: miss.
Declared output was not produced: Cargo.lock
Declared output was not produced: .nsh/out
[airbuild-cache] nsh-toolchain-rust1.100.0-cargo0.102.0-9-v1: nothing to save (no listed path exists).
[airbuild] cache: restored 0 of 1
...
✗ Build failed after 4s.
  Reason: The build script exited unsuccessfully.
  Error: build_script_failed
```

后续成功的原型运行使用了独立的缓存恢复和完整输出，见 [BUILDER_AND_SIMULATOR.md](BUILDER_AND_SIMULATOR.md)。
