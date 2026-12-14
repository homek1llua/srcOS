# ADR-0002 — ABI is a plugin, not a fork

**Status:** accepted

## Context

Supporting four binary formats tempts a design with four kernels or four patched
userlands. That does not scale: every fix has to be made four times, and the
desktop has to know which world a window came from.

## Decision

Model the ABI as a **personality object** selected per process at exec time:

```
srcos-runtime exec app.srcapp
        │
        ├─ personality = "linux"  → own loader + sysroot + ABI shim
        ├─ personality = "native" → own libc, no shim
        ├─ personality = "win32"  → srcNT loader (PE + NT layer)
        ├─ personality = "darwin" → Darling
        └─ personality = "android"→ Waydroid session
```

The kernel exposes a single native syscall interface. Personalities translate
*above* it; none of them may add a kernel fork. `_SRCOS_PERSONALITY` is stamped on
the process and its windows so the desktop can treat all apps uniformly.

## Consequences

- One kernel, one desktop, N runtimes.
- A personality can be replaced (e.g. swap Darling for a future native Mach
  layer) without touching the rest.
- The runtime is the single place where security policy (isolation) is enforced.
