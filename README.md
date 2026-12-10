# Kanbit

A fast, local-first, dark-mode desktop Kanban workspace for managing GitHub Issues across multiple repositories, built with **Tauri v2 (Rust)**, **React 19**, **TypeScript**, and **Tailwind CSS v4**.

## Quick Install (Windows & macOS)

No coding tools or zip files needed:

1. Open the [latest release page](https://github.com/ahmadzamir1403/kanbit/releases/latest).
2. Under **Assets**, download the installer for your OS:
   - **Windows:** **`Kanbit_0.4.0_x64-setup.exe`** *(recommended — adds Start Menu & Desktop shortcuts automatically)*, or **`Kanbit-windows-x64.exe`** for a single-file portable app.
   - **macOS (Apple Silicon & Intel):** **`Kanbit_0.4.0_universal.dmg`** (drag `Kanbit.app` into **Applications**).
3. Double-click to install and launch.
   - *Windows SmartScreen ("Windows protected your PC"):* click **More info**, then **Run anyway**.
   - *macOS Gatekeeper (first launch):* open Terminal once and run `xattr -cr /Applications/Kanbit.app`, or go to **System Settings → Privacy & Security → Open Anyway**.
4. Click the **gear icon** (top-right) to sign in to your GitHub account.

## Features

- **Local-first SQLite cache and outbox:** Reads come directly from a local SQLite database. Drag-and-drop column moves, pins, edits, and comments apply optimistically and sync to GitHub through a persistent outbox queue with automatic retry and rollback.
- **Dual sync modes:** Reflect board status directly to **GitHub Projects v2** (`Status` single-select field via GraphQL), repository **Labels** (`status:*` via REST), or **Hybrid** mode keeping both in sync.
- **Multi-repository Kanban workspace:** Organize issues across organizations and repositories in **Grouped by Repo** mode or **Flat Issue Cards** mode with sub-issue progress, linked Pull Request states, and remembered folder collapse state.
- **Drag-to-pin & verified close:** Drag any issue card into the top pinned strip to pin it without changing status, or drop it into the right-hand **Close issue** lane (with a confirmation dialog and optional closing comment) to close it on GitHub.
- **Themes & custom backgrounds:** Switch between **Obsidian**, **Cyberpunk**, and **Nature** themes or import your own wallpaper with live blur and dim controls.
- **Right-hand issue inspector:** Edit titles and Markdown descriptions inline, switch status columns, update labels and assignees, review sub-issues and linked PRs, and post comments.
- **Command palette (`Ctrl+K`):** Jump directly to any issue, filter by repository, switch themes, toggle display modes, or create a new issue from the keyboard.
- **Interactive product walkthrough:** Click **Demo** in the sidebar or append `?mode=showcase` to open the choreographed Stageshow walkthrough.

## Tech Stack

- **Desktop shell and backend:** Tauri v2, Rust, `tokio`, `rusqlite` (bundled SQLite), `reqwest`, `keyring` (Windows Credential Manager)
- **Frontend:** React 19, TypeScript, Vite 6, Tailwind CSS v4, Zustand, `@dnd-kit/core`, `react-markdown`, `remark-gfm`, `lucide-react`

## Getting Started

### Prerequisites

- Node.js 20+ and npm (or pnpm)
- Rust toolchain (`rustup` / `cargo`) for Tauri desktop builds
- Optional: GitHub CLI (`gh`) for one-click token import

### Browser Preview (Mock Data Mode)

When run outside the Tauri desktop runtime, `src/lib/tauri.ts` automatically falls back to an interactive in-memory workspace seeded from `src/lib/mockData.ts`.

```bash
npm install
npm run dev
```

Open `http://localhost:1420` for the live Kanban workspace, or `http://localhost:1420/?mode=showcase` for the interactive product demo.

### Desktop App (Tauri v2)

```bash
npm install
npm run tauri dev
```

To build a release binary:

```bash
npm run tauri build
```

## Authentication

Tokens are stored exclusively in the OS keyring (`Windows Credential Manager` on Windows, `Keychain` on macOS) and are never exposed to the React frontend. Supported sign-in flows inside **Settings**:

1. **GitHub CLI import:** Reads your active token from `gh auth token`.
2. **Personal Access Token:** Paste a fine-grained or classic PAT with `repo`, `read:org`, and `project` scopes.
3. **GitHub OAuth Device Flow:** Authorize in the browser with an 8-character code.

## Project Layout

```text
kanbit/
├── src/
│   ├── lib/
│   │   ├── types.ts            # Shared TypeScript contracts matching Rust serde camelCase
│   │   ├── tauri.ts            # 17 Tauri IPC commands + 3 events with browser fallback
│   │   └── mockData.ts         # Multi-org dark workspace seed data
│   ├── store/
│   │   └── boardStore.ts       # Zustand state, optimistic actions, event subscriptions
│   ├── components/             # Sidebar, TopBar, PinnedBar, KanbanBoard, Inspector, Modals
│   └── stageshow/              # Interactive Stageshow product demo and ShowcaseView
└── src-tauri/                  # Rust backend (SQLite, auth keyring, GitHub GraphQL/REST, sync engine)
```
