# Cavetto Apple App Icons

This document records the current Cavetto app icon artwork and the Apple platform requirements relevant to preparing production assets.

For current platform requirements, refer to Apple's official documentation:

- [Human Interface Guidelines: App icons](https://developer.apple.com/design/human-interface-guidelines/app-icons/)
- [Creating your app icon using Icon Composer](https://developer.apple.com/documentation/Xcode/creating-your-app-icon-using-icon-composer)
- [Configuring your app icon using an asset catalog](https://developer.apple.com/documentation/xcode/configuring-your-app-icon)

## 1. Current Cavetto artwork

Three square SVG artwork masters are included:

| Variant | Source |
|---|---|
| Light | [cavetto-app-icon-light-1024.svg](../../assets/brand/cavetto/app-icons/cavetto-app-icon-light-1024.svg) |
| Dark | [cavetto-app-icon-dark-1024.svg](../../assets/brand/cavetto/app-icons/cavetto-app-icon-dark-1024.svg) |
| Monochrome | [cavetto-app-icon-monochrome-1024.svg](../../assets/brand/cavetto/app-icons/cavetto-app-icon-monochrome-1024.svg) |

Each artwork has a 1024 × 1024 viewBox. The current artwork contains a full square background and the symbol. It is a design source, not a finished Apple asset catalog or Icon Composer project.

The monochrome artwork is a single-color symbol on the Warm White background. It has not yet been validated as an Apple Tinted appearance asset.

## 2. Apple platform specifications

Apple's app icon layout, masking, and appearance requirements vary by platform. The current HIG specifies:

| Platform | Source canvas | System shape | Format and appearance notes |
|---|---:|---|---|
| iOS, iPadOS, macOS | 1024 × 1024 square | Rounded rectangle applied by the system | Icon Composer layered artwork or supported nonlayered bitmap; supports Default, Dark, Clear Light, Clear Dark, Tinted Light, and Tinted Dark appearances |
| tvOS | 800 × 480 landscape | Rounded rectangle applied by the system | Layered artwork with parallax behavior |
| visionOS | 1024 × 1024 square | Circular shape applied by the system | Layered 3D artwork |
| watchOS | 1088 × 1088 square | Circular shape applied by the system | Layered artwork |

Always verify the current target-specific requirements in the Apple documentation before creating an Xcode asset catalog or submitting an application.

## 3. Shape and system effects

- Provide square or rectangular artwork as required by the target platform.
- Do not bake the system's rounded-rectangle or circular mask into the artwork.
- Keep important content inside the safe area and visually centered.
- Let the system apply its icon masking and supported visual effects.
- Avoid adding static shadows, beveled edges, glows, or lighting effects that conflict with system-rendered effects.
- Preserve the same core Cavetto symbol across appearance variants.

## 4. Icon Composer handoff

Apple recommends Icon Composer for layered icon artwork and appearance-specific control.

For a production handoff:

1. Separate the background and foreground artwork into meaningful layers.
2. Convert any text to vector outlines.
3. Export supported vector layers as SVG where practical.
4. Import the layers into Icon Composer.
5. Preview the icon across supported appearances and target platforms.
6. Export or add the completed icon to the target Xcode project.

The current SVG masters are not yet separated into a complete platform-specific layer package, and no Icon Composer file is included in this repository.

## 5. Current delivery limits

The current Cavetto assets do not yet constitute:

- a complete Xcode asset catalog;
- an Icon Composer project;
- tvOS-specific 800 × 480 artwork;
- watchOS-specific 1088 × 1088 artwork;
- visionOS-specific layered 3D artwork;
- validated Clear or Tinted appearance artwork.

Do not describe the current SVGs as a completed Apple production handoff. Validate the target assets in Icon Composer, Xcode, and on supported device or simulator contexts before release.
