# GPUI Kit: General docs

Copied from <https://gpui-kit.com/docs/> on 2026-11-28. Content from GPUI Kit (<https://gpui-kit.com>), CC BY 4.0 (<https://creativecommons.org/licenses/by/4.0/>).

How GPUI and GPUI Kit work: the app model, rendering, input, text and testing. The site documents the latest release, while Patchwork is on gpui-kit 0.11; check an API against the crate source before relying on it. The two guides Patchwork follows as rules are [design-guides.md](https://gpui-kit.com/design-guides/) and [coding-guides.md](https://gpui-kit.com/coding-guides/); the component list is [components.md](https://gpui-kit.com/components/).

| Page | What it covers |
| --- | --- |
| [Accessibility](accessibility.md) | Build and test accessible GPUI Kit interfaces with AccessKit semantics and actions. |
| [Action](action.md) | Define typed commands and route them through focus, key contexts, and GPUI's dispatch path. |
| [Animation](animation.md) | Choose GPUI element animation, GPUI Base motion, and GPUI Component motion with correct identity, interruption, and reduced-motion behavior. |
| [Icons & Assets](assets.md) | Configure bundled icons and custom assets for GPUI Kit applications. |
| [Auto Update](auto-update.md) | Plan safe update checks, verified downloads, installation, and restart for GPUI Kit desktop apps. |
| [Comparison](comparison.md) | Compare GPUI Kit, Iced, egui, Qt 6, and Slint for desktop application architecture and capabilities. |
| [Context](context.md) | Understand how GPUI provides application, Entity, Window, and async access. |
| [Element](element.md) | Understand GPUI's element tree and low-level rendering lifecycle. |
| [ElementId](element_id.md) | Give GPUI elements stable identity and understand how keyed state survives frames. |
| [Entity](entity.md) | Create, share, read, update, and observe state with GPUI Entity. |
| [Event](event.md) | Use GPUI Events for typed notifications and connect them to Actions. |
| [FAQ](faq.md) | How GPUI Kit relates to Zed's GPUI, the gpui-pre crates and GPUI Fast. |
| [Focus](focus.md) | Build keyboard reachable GPUI views with stable focus handles, focus events, and safe focus traps. |
| [Fonts](fonts.md) | System fonts, theme fonts, per-element overrides, and bundling custom fonts. |
| [FPS Monitor](fps.md) | Read the gpui-fps HUD — what MAX FPS is, why it is derived rather than counted, and what each row measures. |
| [Geometry and color](geometry.md) | Work with GPUI's typed coordinates, layout lengths, and colors in practical UI code. |
| [Getting Started](getting-started.md) | Build your first GPUI Kit desktop application with one dependency and one view. |
| [Global](global.md) | Share application-wide state with GPUI Global, and connect changes to Views and windows. |
| [I18n](i18n.md) | Set up translations, switch locales, and check text behavior in GPUI Kit. |
| [Images](image.md) | How img() and svg() load, decode, size, and cache images, and how to cache remote images over HTTP. |
| [Installation](installation.md) | Install GPUI Kit and the platform dependencies required to build Rust desktop applications on macOS, Windows, and Linux. |
| [KeyBinding](keybinding.md) | Bind GPUI Actions to keys, chords, and focused Key Contexts. |
| [Mobile](mobile.md) | Build an iOS application or embed GPUI Kit in a Swift UIKit container with the experimental gpui-pre-mobile platform. |
| [Multi Window](multi-window.md) | Open multiple GPUI Kit windows, share application state, route work to the right window, and handle closing and restoration. |
| [Native Extensions](native-extension.md) | Integrate native menus and child views with GPUI Kit, including handles, layout, input, lifetime, and platform limits. |
| [Packaging Desktop Apps](packaging.md) | Turn a GPUI Kit release build into a macOS app and DMG, a Windows installer, or a Linux tarball and DEB. |
| [Paint](paint.md) | Draw custom geometry in GPUI and understand the boundary between layout, hit testing, and painting. |
| [Render](render.md) | Turn Entity state into an element tree and understand when GPUI rebuilds a View. |
| [RenderOnce](render-once.md) | Build reusable, declarative GPUI components from owned data. |
| [SharedString](shared-string.md) | Choose and use GPUI's immutable, cheaply cloned text for UI state and components. |
| [Style](style.md) | Style GPUI elements with Tailwind CSS–familiar utilities, typed values, and fluent Rust builders. |
| [SystemNotification](system-notification.md) | Send OS notifications with GPUI, handle activation, and understand GPUI Kit's Notification integration and platform limits. |
| [Task](task.md) | Run asynchronous work with GPUI Task, control its lifetime, and return results to the UI. |
| [Testing](test.md) | Test GPUI Kit applications and GPUI behavior with Rust unit tests, TestAppContext, native UI interactions, layout assertions and CI. |
| [TextSystem](text-system.md) | Shape, measure, lay out, and paint text through GPUI's text system and GPUI Kit components. |
| [View Cache](view-cache.md) | Reuse clean GPUI view subtrees and distinguish view caching from element state, geometry caching, and virtualization. |
| [WebAssembly](webassembly.md) | Build and run GPUI Kit applications in a browser with the repository's WebAssembly examples. |
| [WebView](webview.md) | Embed a native Wry WebView in a GPUI Kit window, with the current platform and overlay limitations. |
| [Window](window.md) | Use GPUI Window for window-local input, focus, rendering, and asynchronous work. |
