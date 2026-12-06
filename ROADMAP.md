# Roadmap

Where gbemu is going. `docs/status.md` says where it is.

1. **The base**: survey, license and attribution, built and traced as the
   reference.
2. **The CPU**, against traces and test programs.
3. **Memory, cartridges, video, sound and input**, behind the interface for
   cores, until the shortest movie syncs.
4. **Movies**: more of them in sync at each step. The number of those, and of
   frames in sync, is the measure.
5. **One binary**, with the modes from forge: standalone, `--core` and the C API,
   then libretro, in forge's standard wrapping. The rest of the base, with button
   mapping (`docs/features.md`).
6. **The lab and the first results.**
7. **Speed** on modest hardware: the core, measured on movies that stay in sync,
   and each mode in use, from the core to the screen. One command measures the
   standard build against the standard in this repository.
8. **More platforms.**

It is complete when it keeps all of
[the commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md).
`docs/status.md` lists those it does not keep yet.
