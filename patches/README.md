# Patches to submodules

The `app` submodule (akshaynexus/OneOS) is pinned at `5bc46fa`. Changes that are not upstream yet live here as
patches, so this fork carries them without repointing the submodule.

Apply from the submodule's root:

```sh
git submodule update --init app
cd app
git apply ../patches/app-a35-ios-16.5-choices.patch
cd ..
```

`app-a35-ios-16.5-choices.patch` (2026-12-10) makes the Galaxy A35 5G (SM-A356, Exynos 1380) offer the A56's
iOS 16.5 (20F66) beside both iOS 27 builds (`OneiosImageChoice.choicesOf`), explains it on the iOS card
(`OneiosSystem`), and names the staged set in the Switch confirm title, message and button instead of always
saying "iOS 27" (`OneiosSystem.shortName`). `OneiosTest` covers the three choices and the A35 gate. The APK it
produces is 0.5.14 (143), `assembleFullDebug`.
