<!-- Repos the user added (one by one or a folder of them): Favorites first, then one section per owner or one list, by
     recent activity or by name; repos hidden from a folder are listed in the Add or edit popover. -->
<script lang="ts">
  import { whatsNew } from "./WhatsNew.svelte";
  import { Search, ArrowDownAZ, ArrowUpDown, Check, ChevronRight, Clock, CloudDownload, Eye, EyeOff, Sparkles, Copy, FolderGit2, FolderMinus, FolderTree, GitBranch, Layers, List, Plus, RefreshCw, Star, TriangleAlert, X } from "@lucide/svelte";
  import ActionRow from "./ActionRow.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Popover from "$lib/components/ui/popover";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { getVersion } from "@tauri-apps/api/app";
  import type { RepoEntry, SkipReason } from "$lib/api";
  import type { RepoModel } from "$lib/model.svelte";
  import { CopyFlash } from "$lib/clipboard.svelte";
  import { pickFolders } from "$lib/dialogs";
  import { prefs } from "$lib/prefs";
  import { ago, baseName } from "$lib/format";

  let { model, onsearch }: { model: RepoModel; onsearch: () => void } = $props();
  let version = $state("");
  getVersion().then((v) => (version = v));
  // Ticks so "2m ago" next to Auto sync stays current.
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 20_000);
    return () => clearInterval(timer);
  });

  let showAdd = $state(false);
  async function add(kind: "repo" | "folder") {
    showAdd = false;
    model.addRepos(kind, await pickFolders(kind));
  }

  // Right-click menu on a repo row.
  let menu = $state<{ x: number; y: number; repo: RepoEntry } | null>(null);
  // Act first: `repo` in the menu reads `menu.repo`, so closing first would leave it null.
  const run = (action: () => void) => () => { action(); menu = null; };
  const flash = new CopyFlash();

  // How the list is laid out (Favorites always first): grouped by owner or one list; by recent activity or by name.
  let group = $state(prefs.get("sidebarPrefs", {}).group ?? "owner");
  let sort = $state(prefs.get("sidebarPrefs", {}).sort ?? "recent");
  function layout(next: { group?: "owner" | "none"; sort?: "recent" | "name" }) {
    group = next.group ?? group;
    sort = next.sort ?? sort;
    prefs.set("sidebarPrefs", { ...prefs.get("sidebarPrefs", {}), group, sort });
  }
  let showLayout = $state(false);

  const sections = $derived.by(() => {
    const favorites = model.favorites;
    // Recent: uncommitted changes count as now (discarding them sends the repo back down, committing keeps it up).
    const when = (r: RepoEntry) => (r.changes ? Infinity : r.lastActivity);
    const order = sort === "name" ? (a: RepoEntry, b: RepoEntry) => baseName(a.path).localeCompare(baseName(b.path)) : (a: RepoEntry, b: RepoEntry) => when(b) - when(a);
    const sorted = [...model.repos].sort(order);
    const pinned = sorted.filter((r) => favorites.includes(r.path));
    const rest = sorted.filter((r) => !favorites.includes(r.path));
    const groups = new Map<string, RepoEntry[]>();
    for (const repo of rest) {
      const key = group === "owner" ? repo.owner : pinned.length ? "All" : "";
      groups.set(key, [...(groups.get(key) ?? []), repo]);
    }
    const byGroup = sort === "name" ? (a: [string, RepoEntry[]], b: [string, RepoEntry[]]) => a[0].localeCompare(b[0]) : (a: [string, RepoEntry[]], b: [string, RepoEntry[]]) => when(b[1][0]) - when(a[1][0]);
    return [...(pinned.length ? [["Favorites", pinned] as const] : []), ...[...groups].sort(byGroup)];
  });

  // The open repo stays in sight: opening one elsewhere (a search result, say) scrolls the list to it.
  $effect(() => {
    if (model.repo) document.getElementById(`repo-${model.repo}`)?.scrollIntoView({ block: "nearest" });
  });


  let showLog = $state(false);
  let showFailure = $state(false);
  $effect(() => { showFailure = model.syncFailure != null; }); // opens by itself when a sync skips branches; closing keeps the ⚠

  /** Why sync skipped a branch (SkipReason in src-tauri/src/actions.rs), and what to do about it. */
  const SKIPPED: Record<SkipReason, { label: string; hint: string }> = {
    diverged: { label: "diverged", hint: "You and the server both have new commits. If you still need it: check it out and pull with rebase or merge. If it's an old branch, ignore this." },
    localChanges: { label: "local changes", hint: "Commit or stash your changes, then sync again." },
    checkedOutElsewhere: { label: "checked out elsewhere", hint: "It's open in another worktree. Update it from there." },
  };
</script>

<!-- A floating panel: its own tint and blur over the app background, no borders; spacing and tint separate the parts. -->
<aside class="panel flex min-w-0 flex-1 flex-col">
  <!-- Room for the window buttons, then the controls; the strip drags the window. -->
  <div data-tauri-drag-region class="flex h-[40px] shrink-0 items-center justify-end gap-1 pr-2 pl-[80px]">
    <!-- Commit search (⌘K): the full field when the strip has room, only its icon when it doesn't. -->
    {#if model.repo && model.hasSources && !model.onboarding}
      <div class="search-slot">
        <button class="search" id="commit-search-open" onclick={onsearch}
          title="Find a text like MOA-854 in commit titles and descriptions, in this repo or all of them.">
          <Search size={13} class="shrink-0" /><span class="label">Search</span><kbd>⌘K</kbd>
        </button>
      </div>
    {/if}
    {#if model.syncFailure}
      {@const failure = model.syncFailure}
      <!-- Skipped branches: stays until dismissed; the friendly reasons first, the raw git output one click away. -->
      <Popover.Root bind:open={showFailure}>
        <Popover.Trigger class="grid size-7 place-items-center text-orange-500/80" id="sync-failure-button"
          title="Some branches weren't updated. Click to see which and why."><TriangleAlert size={13} /></Popover.Trigger>
        <Popover.Content side="right" align="start" class="w-[340px] gap-3 p-3.5">
          <div class="flex items-start gap-2.5">
            <TriangleAlert size={20} class="shrink-0 text-orange-500" />
            <div class="flex flex-col gap-0.5">
              <span class="text-[13px] font-semibold">{failure.title}</span>
              <span class="text-[11px] text-muted-foreground">Nothing was lost: sync never rewrites history or touches uncommitted work.</span>
            </div>
          </div>
          <div class="flex flex-col gap-1">
            {#each failure.reasons as { branch, reason } (branch)}
              <span class="flex items-center gap-1.5 text-[12px]"><GitBranch size={12} class="shrink-0" />{branch} ({SKIPPED[reason].label})</span>
              <span class="pl-[18px] text-[11px] text-muted-foreground">{SKIPPED[reason].hint}</span>
            {/each}
          </div>
          {#if failure.log}
            <button class="flex items-center gap-1 text-[11px] font-medium" id="sync-failure-log-toggle" title="Show the raw git output for the skipped branches" onclick={() => (showLog = !showLog)}>
              <ChevronRight size={10} strokeWidth={3} class="transition-transform {showLog ? 'rotate-90' : ''}" />Raw log
            </button>
            {#if showLog}
              <pre class="h-[140px] overflow-auto rounded-md bg-quinary p-2 font-mono text-[11px] whitespace-pre-wrap select-text">{failure.log}</pre>
            {/if}
          {/if}
          <div class="flex gap-2">
            {#if failure.log}
              <Button variant="secondary" size="sm" onclick={() => flash.copy("log", failure.log)} id="sync-failure-copy" title="Copy the raw log, to paste it into an AI agent or a message">{flash.copied === "log" ? "Copied" : "Copy log"}</Button>
            {/if}
            <span class="flex-1"></span>
            <Button size="sm" onclick={() => (model.syncFailure = null)} id="sync-failure-dismiss" title="Hide this until the next sync">Dismiss</Button>
          </div>
        </Popover.Content>
      </Popover.Root>
    {/if}
  </div>
  <nav class="flex-1 overflow-auto px-2 pb-2" id="repo-sidebar">
    {#each sections as [owner, list], i (owner)}
      <!-- The first section is Favorites when there are any: tiles, two per row. -->
      {@const tiles = i === 0 && list.every((r) => model.favorites.includes(r.path))}
      {#if i === 0}
        <!-- The first header also holds the one subtle icon for how the list is laid out. -->
        <div class="flex items-center pt-1 pb-1 pl-2 text-[11px] font-semibold text-tertiary">
          <span class="flex-1">{owner}</span>
  <Popover.Root bind:open={showLayout}>
    <Popover.Trigger class="layout-trigger" id="sidebar-layout" aria-label="Group and sort repos"><ArrowUpDown size={13} /></Popover.Trigger>
    <Popover.Content side="right" align="start" class="w-[170px] gap-0.5 p-1">
      {#each [["Group", [["owner", "By owner", Layers], ["none", "No groups", List]]], ["Sort", [["recent", "Recent", Clock], ["name", "Name", ArrowDownAZ]]]] as const as [title, options] (title)}
        <span class="layout-title">{title}</span>
        {#each options as [value, label, Icon] (value)}
          {@const on = title === "Group" ? group === value : sort === value}
          <button class="layout-option" id="sidebar-{title.toLowerCase()}-{value}"
            onclick={() => layout(title === "Group" ? { group: value as "owner" | "none" } : { sort: value as "recent" | "name" })}>
            <Icon size={12} />{label}{#if on}<Check size={12} class="ml-auto" />{/if}
          </button>
        {/each}
      {/each}
    </Popover.Content>
  </Popover.Root>
        </div>
      {:else if owner}<div class="px-2 pt-4 pb-1 text-[11px] font-semibold text-tertiary">{owner}</div>{:else}<div class="pt-3"></div>{/if}
      <div class:pins={tiles}>
        {#each list as repo (repo.path)}
          {@const dot = model.changesDot(repo)}
          <button
            class="repo"
            class:pin={tiles}
            class:row={!tiles}
            class:active={model.repo === repo.path}
            aria-current={model.repo === repo.path ? "true" : undefined}
            id="repo-{repo.path}"
            title={tiles ? baseName(repo.path) : undefined}
            onclick={() => model.open(repo.path)}
            oncontextmenu={(e) => { e.preventDefault(); menu = { x: e.clientX, y: e.clientY, repo }; }}
          >
            {#if !tiles}
              <!-- Hidden until hover: it grows in from the left and pushes the name right. No tooltip
                   (aria-label only). A span, not a button: it sits inside the row's <button>. Favorites: right click. -->
              <span class="tools">
                <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                <span role="button" tabindex="0" class="row-tool" id="repo-copy-path-{baseName(repo.path)}" aria-label="Copy the full path"
                  onclick={(e) => { e.stopPropagation(); flash.copy(repo.path, repo.path); }}>
                  {#if flash.copied === repo.path}<Check size={13} class="text-green-500" />{:else}<Copy size={13} />{/if}
                </span>
              </span>
            {/if}
            <span class="name">{baseName(repo.path)}</span>
            {#if tiles}<span class="owner">{repo.owner}</span>{/if}
            {#if dot}
              <!-- Uncommitted changes in that repo: pulsing until you open it, then still; gone once it's clean. -->
              <span class="changes" class:new={dot === "new"} id="repo-changes-{baseName(repo.path)}"
                title={dot === "new" ? "Uncommitted changes, new since you last opened it" : "Uncommitted changes"}></span>
            {/if}
          </button>
        {/each}
      </div>
    {/each}
    <!-- Last row of the list: add a repo or a folder whose repos are all listed, and edit what was added. -->
    <Popover.Root bind:open={showAdd}>
      <Popover.Trigger class="add-repo" id="add-repos" title="Add or edit repositories: one or more repos, or a folder with several">
        <Plus size={14} class="shrink-0" />Add or edit repositories
      </Popover.Trigger>
      <Popover.Content side="right" align="start" class="max-h-[70vh] w-[300px] gap-1 overflow-auto p-1.5">
        <ActionRow title="Add repository" detail="One or more git repos, picked one by one" icon={FolderGit2} color="#8b7bff" id="add-repository" onclick={() => add("repo")} />
        <ActionRow title="Add folder of repos" detail="Every repo inside it; new ones show up by themselves" icon={FolderTree} color="#2fc4b2" id="add-folder" onclick={() => add("folder")}
          example="pick your Dev folder: all 20 repos inside show up, and the one you clone tomorrow too." />
        <!-- What was added, to take it out again (nothing is deleted from disk), and repos hidden from a folder. -->
        {#each [["Folders", model.sources.folders, FolderTree], ["Repositories", model.sources.repos, FolderGit2], ["Hidden", model.hiddenRepos, EyeOff]] as const as [title, paths, Icon] (title)}
          {#if paths.length}
            <span class="source-title">{title}</span>
            {#each paths as path (path)}
              <div class="source" id="source-{title.toLowerCase()}-{baseName(path)}" title={path}>
                <Icon size={12} class="shrink-0" /><span class="flex-1 truncate">{baseName(path)}</span>
                {#if title === "Hidden"}
                  <button id="source-show-{baseName(path)}" onclick={() => model.unhideRepo(path)}><Eye size={12} />Show</button>
                {:else}
                  <button id="source-remove-{baseName(path)}" aria-label="Remove {baseName(path)} from the sidebar"
                    onclick={() => (title === "Folders" ? model.removeFolder(path) : model.removeRepo(path))}><X size={12} /></button>
                {/if}
              </div>
            {/each}
          {/if}
        {/each}
      </Popover.Content>
    </Popover.Root>
  </nav>
  {#if menu}
    {@const repo = menu.repo}
    {@const folderName = repo.folder ? baseName(repo.folder) : ""}
    <ContextMenu x={menu.x} y={menu.y} id="repo-menu" class="w-[230px]" onclose={() => (menu = null)}>
      <button class="menu-item" title={repo.path} id="repo-menu-copy-path" onclick={run(() => flash.copy(repo.path, repo.path))}>
        <Copy size={13} />Copy full path
      </button>
      {@const isFavorite = model.favorites.includes(repo.path)}
      <button class="menu-item" id="repo-menu-favorite" onclick={run(() => model.toggleFavorite(repo.path))}>
        <Star size={13} fill={isFavorite ? "currentColor" : "none"} />{isFavorite ? "Remove from Favorites" : "Add to Favorites"}
      </button>
      <div class="menu-separator"></div>
      <button class="menu-item" title={repo.folder ? `Hide it from the sidebar; the rest of "${folderName}" stays. Bring it back from Add or edit repositories. Nothing is deleted from disk.` : "Take it out of the sidebar. Nothing is deleted from disk."}
        id="repo-menu-remove" onclick={run(() => model.removeRepo(repo.path))}><X size={13} />Remove from sidebar</button>
      {#if repo.folder}
        <button class="menu-item" title="Stop listing every repo in this folder. Nothing is deleted from disk." id="repo-menu-remove-folder" onclick={run(() => model.removeFolder(repo.folder!))}>
          <FolderMinus size={13} /><span class="truncate">Remove folder "{folderName}"</span>
        </button>
      {/if}
    </ContextMenu>
  {/if}
  {#if model.syncStatus}
    <!-- Last action's result (sync, checkout, pull…). -->
    <div class="enter line-clamp-2 shrink-0 px-2.5 py-2 text-[10px] text-tertiary" title={model.syncStatus} id="sync-status">{model.syncStatus}</div>
  {/if}
  <!-- Dock: pull now and Auto sync on top, What's new and GitHub under them. -->
  <div class="dock">
    <div class="flex items-stretch gap-0.5">
      <button class="pull" onclick={() => model.sync()} disabled={!model.repo || model.isSyncing} id="sync-button"
        title="Pull now: updates every branch that's behind. Skips unpushed or uncommitted work.">
        <CloudDownload size={15} class="shrink-0 {model.isSyncing ? 'animate-pulse' : ''}" />
        <span class="text"><b>Pull now</b>
          <small id="last-synced">{model.isSyncing || model.isAutoSyncing ? "syncing…" : model.lastSynced ? `synced ${ago(model.lastSynced / 1000, now)}` : "not synced yet"}</small></span>
      </button>
      <!-- Auto sync is global: every repo, same setting. -->
      <button class="auto" aria-pressed={model.autoSyncOn} id="auto-sync" onclick={() => model.setAutoSync(!model.autoSyncOn)}
        title={`Auto sync ${model.autoSyncOn ? "on" : "off"}: fetches and fast-forwards every 5 min.`}>
        {#if model.isAutoSyncing}<RefreshCw size={12} class="animate-spin" />{:else}Auto{/if}<span class="switch"></span>
      </button>
    </div>
    <div class="flex items-center gap-0.5">
      <!-- Opens this version's "What's new"; the dot stays until it's been read. -->
      <button class="dock-row" id="app-version" onclick={() => whatsNew.open()}>
        <Sparkles size={13} class="shrink-0" />What's new
        {#if whatsNew.unread}<span class="news-dot"></span>{/if}
        <small>v{version}</small>
      </button>
      <button class="dock-icon" id="github-link" aria-label="Open joacomonte on GitHub" title="GitHub: joacomonte" onclick={() => openUrl("https://github.com/joacomonte")}>
        <!-- GitHub mark (lucide has no brand icons). -->
        <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>
      </button>
    </div>
  </div>
</aside>

<style>
  /* The panel: a tint of the sidebar color over a blur of the background, lifted by a soft offset shadow. */
  .panel {
    border-radius: 14px; overflow: hidden;
    background: color-mix(in oklab, var(--sidebar) 62%, transparent);
    -webkit-backdrop-filter: blur(24px) saturate(1.4); backdrop-filter: blur(24px) saturate(1.4);
    box-shadow: 0 1px 2px oklch(0 0 0 / 0.05), 0 10px 30px -12px oklch(0 0 0 / 0.22);
  }
  @media (prefers-color-scheme: dark) {
    .panel { background: color-mix(in oklab, var(--sidebar) 55%, transparent); box-shadow: 0 1px 2px oklch(0 0 0 / 0.35), 0 12px 32px -12px oklch(0 0 0 / 0.6); }
  }
  /* One focus ring for everything here: inside the shape, so the panel's clip never cuts it. */
  .panel :global(:is(button, [role="button"]):focus-visible) { outline: 2px solid var(--ring); outline-offset: -2px; }

  /* Repos: rows for the list, two-column tiles for Favorites. Selected = lifted onto its own surface. */
  .repo { position: relative; text-align: left; }
  .repo:hover { background: oklch(0.5 0 0 / 0.08); }
  .repo.active { background: var(--popover); box-shadow: 0 1px 2px oklch(0 0 0 / 0.08), 0 4px 12px -4px oklch(0 0 0 / 0.16); }
  .repo.active .name { font-weight: 600; color: var(--foreground); }
  @media (prefers-color-scheme: dark) {
    .repo:hover { background: oklch(1 0 0 / 0.06); }
    .repo.active { box-shadow: 0 1px 2px oklch(0 0 0 / 0.4), 0 6px 16px -6px oklch(0 0 0 / 0.6); }
  }
  .row { display: flex; width: 100%; height: 30px; align-items: center; gap: 8px; margin: 1px 0; padding: 0 9px; border-radius: 9px; font-size: 13px; }
  .row .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pins { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; padding: 2px 0 4px; }
  .pin { display: flex; min-width: 0; flex-direction: column; gap: 2px; padding: 9px 22px 9px 10px; border-radius: 11px; background: var(--quinary); }
  .pin .name { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; font-size: 12px; font-weight: 600; line-height: 1.25; }
  .pin .owner { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 11px; color: var(--tertiary); }
  .pin .changes { position: absolute; top: 11px; right: 10px; }
  .pin.active .owner { color: var(--muted-foreground); }

  /* 13–14px with real contrast: at 10px and tertiary grey they vanished on non-retina Windows screens. */
  .changes { width: 7px; height: 7px; flex-shrink: 0; border-radius: 99px; background: var(--muted-foreground); opacity: 0.8; }
  .changes.new { opacity: 1; background: var(--primary); animation: changes 1.8s ease-out infinite; }
  @keyframes changes { 0% { box-shadow: 0 0 0 0 color-mix(in oklab, var(--primary) 70%, transparent); } 70%, 100% { box-shadow: 0 0 0 6px transparent; } }
  @media (prefers-reduced-motion: reduce) { .changes.new { animation: none; } }
  /* The tools take no room (the gap included) until the row is hovered; then each grows in and pops, staggered. */
  .tools { display: flex; min-width: 0; flex-shrink: 0; overflow: hidden; margin: 0 -8px 0 0; transition: margin 0.22s var(--ease, ease); }
  .repo:hover .tools, .repo:focus-within .tools { margin: 0 0 0 -4px; }
  .row-tool {
    display: grid; place-items: center; width: 0; min-width: 0; height: 22px; padding: 0; overflow: hidden; border-radius: 5px; color: var(--muted-foreground);
    opacity: 0; transform: scale(0.3) rotate(-72deg); pointer-events: none;
    transition: width 0.22s var(--ease, ease), opacity 0.18s, transform 0.32s cubic-bezier(0.34, 1.56, 0.64, 1);
  }
  .repo:hover .row-tool, .repo:focus-within .row-tool { width: 22px; opacity: 1; transform: none; pointer-events: auto; }
  .row-tool:hover { color: var(--foreground); background: oklch(0.5 0 0 / 0.15); }
  .repo .row-tool:active { transform: scale(0.8); }
  @media (prefers-reduced-motion: reduce) { .tools, .row-tool { transition: none; } }

  /* Add: the list's last row, quieter than a repo. */
  :global(.add-repo) {
    display: flex; width: 100%; height: 30px; align-items: center; gap: 8px; margin-top: 8px; padding: 0 9px; border-radius: 9px;
    font-size: 12.5px; color: var(--tertiary);
  }
  :global(.add-repo:hover), :global(.add-repo[data-state="open"]) { color: var(--foreground); background: oklch(0.5 0 0 / 0.08); }

  /* Dock: one tinted block at the bottom of the panel. */
  .dock { display: flex; flex-shrink: 0; flex-direction: column; gap: 2px; margin: 0 8px 8px; padding: 4px; border-radius: 12px; background: var(--quinary); }
  .dock button:hover:not(:disabled) { background: oklch(0.5 0 0 / 0.08); }
  .pull { display: flex; min-width: 0; flex: 1; align-items: center; gap: 9px; height: 36px; padding: 0 9px; border-radius: 9px; text-align: left; }
  .pull:disabled { opacity: 0.45; }
  .pull .text { display: flex; min-width: 0; flex-direction: column; line-height: 1.25; }
  .pull b { font-size: 12.5px; font-weight: 600; }
  .pull small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 10.5px; color: var(--tertiary); }
  .auto { display: flex; flex-shrink: 0; align-items: center; gap: 6px; padding: 0 8px; border-radius: 9px; font-size: 11px; font-weight: 600; color: var(--tertiary); }
  .switch { position: relative; width: 26px; height: 16px; flex-shrink: 0; border-radius: 99px; background: oklch(0.5 0 0 / 0.3); transition: background 0.2s var(--ease, ease); }
  .switch::after { content: ""; position: absolute; top: 2px; left: 2px; width: 12px; height: 12px; border-radius: 99px; background: white; box-shadow: 0 1px 2px oklch(0 0 0 / 0.3); transition: transform 0.2s var(--ease, ease); }
  .auto[aria-pressed="true"] .switch { background: var(--primary); }
  .auto[aria-pressed="true"] .switch::after { transform: translateX(10px); }
  .dock-row { display: flex; min-width: 0; flex: 1; align-items: center; gap: 8px; height: 28px; padding: 0 9px; border-radius: 9px; font-size: 12px; color: var(--muted-foreground); }
  .dock-row:hover { color: var(--foreground); }
  .dock-row small { margin-left: auto; font-size: 11px; color: var(--tertiary); font-variant-numeric: tabular-nums; }
  .dock-icon { display: grid; width: 28px; height: 28px; flex-shrink: 0; place-items: center; border-radius: 9px; color: var(--tertiary); }
  .dock-icon:hover { color: var(--foreground); }
  .news-dot { width: 6px; height: 6px; flex-shrink: 0; border-radius: 99px; background: var(--primary); box-shadow: 0 0 0 0 var(--primary); animation: news 2s ease-out infinite; }
  @keyframes news { 70% { box-shadow: 0 0 0 5px transparent; } 100% { box-shadow: 0 0 0 0 transparent; } }
  @media (prefers-reduced-motion: reduce) { .news-dot { animation: none; } }

  .search-slot { min-width: 0; flex: 1; container-type: inline-size; }
  .search {
    display: flex; width: 100%; align-items: center; gap: 6px; height: 26px; padding: 0 8px; border-radius: 8px;
    font-size: 12px; color: var(--tertiary); background: var(--quinary);
  }
  .search:hover { color: var(--muted-foreground); background: oklch(0.5 0 0 / 0.12); }
  .search kbd { margin-left: auto; font-family: inherit; font-size: 10px; color: var(--tertiary); }
  @container (max-width: 96px) {
    .search { width: 26px; justify-content: center; padding: 0; margin-left: auto; }
    .search .label, .search kbd { display: none; }
  }
  :global(.layout-trigger) { display: grid; place-items: center; width: 26px; height: 26px; border-radius: 6px; color: var(--tertiary); opacity: 0.7; transition: opacity 0.15s, background 0.15s; }
  :global(.layout-trigger:hover), :global(.layout-trigger[data-state="open"]) { opacity: 1; color: var(--foreground); background: oklch(0.5 0 0 / 0.08); }
  .layout-title { padding: 6px 8px 2px; font-size: 10.5px; font-weight: 600; color: var(--tertiary); }
  .layout-option { display: flex; align-items: center; gap: 7px; height: 26px; padding: 0 8px; border-radius: 5px; font-size: 12px; }
  .layout-option:hover { background: oklch(0.5 0 0 / 0.1); }
  .source-title { padding: 10px 8px 2px; font-size: 10.5px; font-weight: 600; color: var(--tertiary); }
  .source { display: flex; height: 28px; align-items: center; gap: 8px; padding: 0 4px 0 8px; border-radius: 5px; font-size: 12.5px; color: var(--muted-foreground); }
  .source:hover { background: oklch(0.5 0 0 / 0.08); }
  .source button { display: flex; align-items: center; gap: 4px; height: 22px; padding: 0 6px; border-radius: 5px; font-size: 11px; color: var(--tertiary); opacity: 0; transition: opacity 0.15s; }
  .source:hover button, .source button:focus-visible { opacity: 1; }
  .source button:hover { color: var(--foreground); background: oklch(0.5 0 0 / 0.12); }
</style>
