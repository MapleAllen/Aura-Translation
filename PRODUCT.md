# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Aura serves people who translate short passages while reading or writing in another desktop app. The redesign also serves first-time users evaluating the open-source download without a translation account or a running local model.

## Product Purpose

Aura makes a translation available beside the user's current work. The primary experience is a compact result window. Users can expand it when they need to compare the source and translation or revise the source.

The redesign must let a first-time user enter their own text and get a real online guest translation without supplying an API key or setting up a provider.

## Operating Context

The shared Svelte interface runs in Tauri desktop windows on macOS, Windows, and Linux. Users can open Aura from the tray or the desktop window. Triggering options depend on the desktop session. Linux Wayland uses the visible paste or typing workflow.

## Capabilities and Constraints

User-configured providers, local history, and system credential storage are current capabilities. The initial guest flow detects the source language, translates into Simplified Chinese, and accepts up to 500 characters. It requires an operated gateway with its own upstream credentials and usage limits. The production host and upstream provider remain open decisions.

## Product Principles

- A new user can reach an editable trial and get a result before configuring a provider.
- A frequent user can read and copy a translation from the compact window.
- Expansion makes room for comparison and editing on demand.
- The interface identifies when a guest translation sends text to the online service.
