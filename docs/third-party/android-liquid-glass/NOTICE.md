# AndroidLiquidGlass

Copyright 2025 Kyant. Licensed under the Apache License, Version 2.0.
The full license accompanies this notice.

Upstream: https://github.com/Kyant0/AndroidLiquidGlass
Reference commit: 65ab177e90e5c1d8c62e70cf7755841982da65f6

The lens treatment, rounded-rectangle gradient, saturation coefficients and
material styling are adapted from the upstream project. References include
backdrop/src/commonMain/kotlin/com/kyant/backdrop/internal/Shaders.kt,
effects/Lens.kt, effects/Blur.kt, effects/ColorFilter.kt, highlight/HighlightStyle.kt and
app/src/commonMain/kotlin/com/kyant/backdrop/catalog/components/LiquidBottomTabs.kt.

Nofish modifications (2026-12-17)

The Windows renderer adapts the circular lens profile and saturation
weights to desktop wallpaper samples. Rust code computes paired rounded
edges, directional highlights and premultiplied BGRA pixels. The CPU
filter uses a globally aligned sampling grid, a separable discrete
Gaussian with clamped edges and bilinear reconstruction. The Android
framework and shaders are not bundled or executed.
