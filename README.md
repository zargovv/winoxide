# Winoxide

Responsive companions to Windows' own tools, built on lithe. They run beside
the stock ones and disable nothing. First: a Task Manager. Next: Explorer.

| Path | What |
| --- | --- |
| `crates/tasks-core` | The model: snapshots, grouping, rates, startup entries, services, actions. `sys/win` talks to Windows |
| `crates/tasks` | The app |
| `docs/decisions.md` | How it stays responsive and safe; what Explorer must do about dragging |
| `docs/design-guidelines.md` | Identity and rules |

```bash
./run-windows.sh     # build and start on the Windows desktop
./check.sh           # formatting, lints for Linux and Windows, tests
```

Keys: arrows choose and unfold, `Delete` ends, `Ctrl+F` searches, `Ctrl+1`…`4`
change the page, `Esc` backs out.
`TASKS_TRACE=1` prints frame times; `TASKS_DEMO` runs scripted steps.
`probe` (an example of `tasks-core`) prints what the sampler sees.
