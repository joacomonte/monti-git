<!-- Virtualized commit list: only the rows on screen are in the DOM. Rows touch so the graph lines stay continuous. -->
<script lang="ts">
  import { Archive, ArchiveRestore, ArrowRight, Copy, Ellipsis, Focus, GitCommitHorizontal, LoaderCircle, PackageOpen, Sparkles, Trash2 } from "@lucide/svelte";
  import { api, WORKTREE_ID, type Advice, type Card, type Commit, type GithubStatus } from "$lib/api";
  import type { RepoModel } from "$lib/model.svelte";
  import { CopyFlash } from "$lib/clipboard.svelte";
  import { edited, plural, subject, when } from "$lib/format";
  import { branchBadges, isHead, isRemote, isTag, localName, refName, unpushed } from "$lib/refs";
  import { mergeState, type MergeState } from "$lib/cards";
  import GraphCell, { LANE, PAD, laneColor } from "./GraphCell.svelte";
  import RefBadge from "./RefBadge.svelte";
  import ActionRow from "./ActionRow.svelte";
  import DeleteBranch from "./DeleteBranch.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import Modal from "./Modal.svelte";
  import BranchActions from "./BranchActions.svelte";
  import StartFeature from "./StartFeature.svelte";
  import UpdatePanel from "./UpdatePanel.svelte";
  import PrBadge from "./PrBadge.svelte";
  import DeployStatus from "./DeployStatus.svelte";
  import EditCommits from "./EditCommits.svelte";

  let { model }: { model: RepoModel } = $props();
  const commits = $derived(model.history.commits);

  const ROW = 68; // two lines: branch badges (or the uncommitted row) above the subject
  const CARD = 84; // Commits collapsed: a row with branch rows (name, last commit, stacked ticks | next step, Focus, ⋯)
  const LINE = 44; // plain commit: date · subject · author on one line
  const QUIET = 32; // merge without refs: a short single-line row, so real commits lead

  // Menus: right-click on a plain commit, a branch pill (or a branch row).
  let menu = $state<
    | { kind: "commit"; commit: Commit; x: number; y: number }
    | { kind: "branch"; name: string; commit: Commit; x: number; y: number }
    | { kind: "stash"; commit: Commit; x: number; y: number }
    | { kind: "worktree"; commit: Commit; x: number; y: number }
    | null
  >(null);
  const flash = new CopyFlash(500);
  async function copy(key: string, text: Promise<string> | string) {
    await flash.copy(key, text);
    setTimeout(() => (menu = null), 500); // the ✓ shows, then the menu goes
  }

  // Centered over the graph: merge/rebase from the base, delete, new branch.
  let dialog = $state<{ kind: "update" | "delete"; card: Card } | { kind: "new"; from: string } | { kind: "edit"; from: string } | null>(null);

  const branchOf = (c: Commit) => branchBadges(c.refs).find((b) => !isTag(b.ref));

  // MARK: Branch cards (Commits collapsed): their facts, fetched only for the rows on screen.

  /** The base and the environments are what the others compare against: they stay plain pills. */
  const hasCard = (ref: string) => {
    const name = localName(refName(ref));
    return !isTag(ref) && name !== localName(model.history.base ?? "") && !model.history.environments.some((e) => localName(e) === name);
  };
  // Kept across reloads (shown until refetched, so nothing jumps); asked again after each history load.
  let cards = $state.raw(new Map<string, Card>());
  let asked: { for: unknown; refs: Set<string> } = { for: null, refs: new Set() };
  $effect(() => {
    void model.repo;
    cards = new Map(); // another repo: nothing of the previous one
  });
  $effect(() => {
    const loaded = commits, repo = model.repo, base = model.history.base;
    if (!model.branchesOnly || model.focus || !base || !repo) return;
    if (asked.for !== loaded) asked = { for: loaded, refs: new Set() };
    const refs = [...new Set(commits.slice(start, end).flatMap((c) => branchBadges(c.refs).map((b) => refName(b.ref))))].filter((ref) => hasCard(ref) && !asked.refs.has(ref));
    if (!refs.length) return;
    const targets = model.targets;
    let stale = false;
    const timer = setTimeout(async () => {
      refs.forEach((ref) => asked.refs.add(ref)); // here, not before: a scroll cancels the timer and these must be asked again
      const found = await api.branchStatus(repo, refs, base, targets).catch(() => []);
      if (stale || model.repo !== repo) return;
      const next = new Map(cards);
      for (const f of found) next.set(f.ref, { ...f, local: localName(f.ref) });
      cards = next;
    }, 250); // scrolling settles first
    return () => { stale = true; clearTimeout(timer); };
  });
  const cardOf = (ref: string): Card | null => cards.get(refName(ref)) ?? null;

  // GitHub (pull requests and deploys): asked again with each history load, and every 5 s while a deploy runs.
  const NO_GITHUB: GithubStatus = { pullRequests: {}, deploys: [] };
  let github = $state.raw<GithubStatus>(NO_GITHUB);
  $effect(() => {
    const repo = model.repo;
    void model.history;
    if (!repo) return;
    let stale = false, timer: ReturnType<typeof setTimeout> | undefined;
    const load = () => api.githubStatus(repo).then((found) => {
      if (stale || model.repo !== repo) return;
      github = found;
      if (found.deploys.some((d) => d.state === "queued" || d.state === "running")) timer = setTimeout(load, 5000);
    }, () => {});
    load();
    return () => { stale = true; clearTimeout(timer); };
  });
  $effect(() => {
    void model.repo;
    github = NO_GITHUB; // another repo: nothing of the previous one's
  });
  /** The deploy of the commit a card points at: running first, else the newest. Never another commit's. */
  const deployOf = (sha: string) => {
    const mine = github.deploys.filter((d) => d.sha === sha);
    return mine.find((d) => d.state === "queued" || d.state === "running") ?? mine[0] ?? null;
  };
  const isPending = (ref: string) => hasCard(ref) && !!model.history.base && !cardOf(ref);
  /** The uncommitted row: its file count is the checked-out card's Commit tile. */
  const worktree = $derived(commits.find((c) => c.id === WORKTREE_ID));

  /** Only branches with something to say get status icons. */
  const hasStatus = (card: Card) => card.firstParentCount > 0 || card.behindBase > 0 || mergeState(card) != null;

  // MARK: Branch rows: the next step (the first one missing), with a dry run before bringing the base in.

  /** A step running on a row (its spinner text), or a dry run's result: kept while the branch is as far behind as when
   *  it was checked, so a base that moved asks again. */
  type Flow = { phase: "busy"; text: string } | { phase: "checked"; behind: number; advice: Advice };
  let flows = $state<Record<string, Flow>>({});
  $effect(() => {
    void model.repo;
    flows = {}; // another repo: no dry run of the previous one's
  });
  async function track(local: string, text: string, work: () => Promise<unknown>) {
    flows[local] = { phase: "busy", text };
    try { await work(); } finally { delete flows[local]; }
  }
  async function checkConflicts(card: Card, behind: number) {
    const repo = model.repo, base = model.history.base;
    if (!repo || !base) return;
    flows[card.local] = { phase: "busy", text: `Checking against ${localName(base)}…` };
    const advice = await api.updateAdvice(repo, card.local, base).catch(() => null);
    if (model.repo !== repo) return;
    if (advice) flows[card.local] = { phase: "checked", behind, advice };
    else delete flows[card.local]; // couldn't tell: back to "Check conflicts"
  }
  /** Whether the recommended way stops on conflicts (advice.rs picks a rebase that replays cleanly, else 1 commit). */
  const conflicts = (a: Advice) => (a.recommended === "rebase" ? (a.rebaseConflicts ?? a.mergeConflicts.length > 0) : a.mergeConflicts.length > 0);
  const METHOD = { merge: "merge", rebase: "rebase", squashRebase: "squash + rebase" };
  async function bringIn(card: Card, advice: Advice) {
    const method = advice.recommended!;
    // A rebase of a pushed branch needs a force push after: the update dialog offers it as its own step.
    if (advice.pushed && method !== "merge") return void (dialog = { kind: "update", card });
    const base = localName(model.history.base ?? "");
    await track(card.local, method === "merge" ? `Merging ${base}…` : `Rebasing onto ${base}…`, () => model.updateFromParent(card, method));
  }
  /** Conflicts: merges on the checked-out branch and stops in the resolver (only there; elsewhere it aborts). Another
   *  branch is checked out first; with uncommitted changes the checkout asks what to do, then this is clicked again. */
  async function bringInAndResolve(card: Card) {
    const repo = model.repo;
    if (!repo) return;
    if (!model.isCurrent(card.local)) {
      if (await api.changedFileCount(repo).catch(() => 1)) return model.checkout(card.local);
      await model.runCheckout(card.local, null);
      if (!model.isCurrent(card.local)) return;
    }
    await track(card.local, `Merging ${localName(model.history.base ?? "")}…`, () => model.updateFromParent(card, "merge"));
  }

  type Pill = { label: string; tip: string; run: () => unknown; disabled?: boolean; quiet?: boolean; arrow?: boolean };
  type Next = { busy: string } | { note?: { ok: boolean; text: string; how?: string; tip?: string }; main: Pill; alt?: Pill } | null;
  /** The row's one action, the first step missing: Commit → Push → bring the base in (dry run first) → Delete once
   *  merged everywhere. Nothing when only merging into the base or environments is left (that's a PR, on GitHub). */
  function nextOf(card: Card | null, ref: string, changed: number, behind: number, merge: MergeState): Next {
    const flow = card ? flows[card.local] : undefined;
    if (flow?.phase === "busy") return { busy: flow.text };
    if (isRemote(ref)) return { main: { label: "Check out", tip: "Only on the server\nCreates it here from origin and switches to it", arrow: true, run: () => model.checkout(refName(ref)) } };
    if (changed) return { main: { label: "Commit", tip: `${plural(changed, "changed file")} not committed${edited(worktree!.date)}\nOpens the commit form on the uncommitted row`, arrow: true, run: () => model.select(WORKTREE_ID) } };
    if (!card) return null;
    if (card.unpushed) return { main: { label: `Push ${card.unpushed}`, disabled: model.isSyncing, arrow: true,
      tip: `${plural(card.unpushed, "commit")} not pushed yet${card.hasUpstream ? "" : ": the branch was never pushed"}\nSends them to origin, without switching`,
      run: () => track(card.local, `Pushing ${card.unpushed}…`, () => model.push(card.local)) } };
    if (behind) {
      const base = localName(model.history.base ?? "main");
      const why = `${plural(behind, "commit")} on ${base} this branch doesn't have`;
      if (flow?.phase !== "checked" || flow.behind !== behind) return { main: { label: "Check conflicts", disabled: model.isSyncing, arrow: true,
        tip: `${why}\nDry run in memory: would bringing ${base} in conflict? Changes nothing`, run: () => checkConflicts(card, behind) } };
      const advice = flow.advice;
      if (conflicts(advice)) {
        const files = advice.mergeConflicts;
        return { note: { ok: false, text: files.length ? `${plural(files.length, "file")} conflict` : "Conflicts", tip: files.join("\n") || advice.reason },
          main: { label: "Bring in & resolve", quiet: true, disabled: model.isSyncing, arrow: true, run: () => bringInAndResolve(card),
            tip: `${model.isCurrent(card.local) ? "" : `Checks out ${card.local}, then `}merges ${base} and stops in the resolver` } };
      }
      const note = { ok: true, text: "No conflicts", how: advice.recommended ? METHOD[advice.recommended] : undefined, tip: advice.reason };
      // Uncommitted changes in the way (advice.rs leaves nothing recommended): commit them first.
      if (!advice.recommended) return { note, main: { label: `Bring in ${behind}`, disabled: true, arrow: true, tip: advice.reason, run: () => {} },
        alt: { label: "Commit first", quiet: true, tip: "Opens the commit form on the uncommitted row", run: () => model.select(WORKTREE_ID) } };
      const rewrites = advice.pushed && advice.recommended !== "merge";
      return { note, main: { label: `Bring in ${behind}`, disabled: model.isSyncing, arrow: true, run: () => bringIn(card, advice),
        tip: `${advice.reason}\n${rewrites ? `Opens the update dialog: a ${METHOD[advice.recommended]} of a pushed branch needs a force push after` : `${advice.recommended === "merge" ? `Merges ${base} into ${card.local}` : `${METHOD[advice.recommended]} of ${card.local} onto ${base}`} (recommended)`}` } };
    }
    if (merge?.kind === "done") return { main: { label: "Delete", tip: `In ${merge.done.join(", ")} · safe to delete\nChecks with the server, then shows the options`, run: () => (dialog = { kind: "delete", card }) } };
    return null;
  }

  type Tick = { mark: "done" | "todo" | "off"; label: string; tip: string };
  /** Where the branch is, never redundant: the chain Committed → Pushed → environments → base shows its furthest done
   *  step (the base counts as past the environments) and, if it's Committed or Pushed, its first missing one; never a
   *  missing environment. Unsynced (red) only when behind the base. 1–3 lines. */
  function ticksOf(card: Card, changed: number, behind: number, merge: MergeState): Tick[] {
    const base = localName(model.history.base ?? "main");
    const out: Tick[] = [];
    if (changed) out.push({ mark: "todo", label: "Committed", tip: `${plural(changed, "changed file")} not committed` });
    else if (card.unpushed) out.push({ mark: "done", label: "Committed", tip: "Committed: nothing pending" },
      { mark: "todo", label: "Pushed", tip: `${plural(card.unpushed, "commit")} only on this computer${card.hasUpstream ? "" : ": never pushed"}` });
    else {
      const furthest = merge?.done.includes(base) ? base : merge?.done.at(-1);
      // How it got there, per target (merged, squashed…), and what's still missing.
      const where = card.promotion.map(([t, missing, how]) => `${localName(t)}: ${missing ? `not yet (${plural(missing, "commit")})` : how || "in it"}`).join("\n");
      out.push(furthest ? { mark: "done", label: furthest, tip: where } : { mark: "done", label: "Pushed", tip: "Pushed: everything is on origin" });
    }
    if (behind) out.push({ mark: "off", label: "Unsynced", tip: `${plural(behind, "commit")} on ${base} this branch doesn't have` });
    return out;
  }

  /** Branches only: a branch row is just its cards, count, date and author, on one line (no subject). */
  const bare = (c: Commit) => model.branchesOnly && !model.focus && c.id !== WORKTREE_ID && !c.stash;
  /** Branches only: the branch whose status line goes under the row (first pill with something to say). */
  const collapsedOf = (c: Commit) => (bare(c) ? branchBadges(c.refs).map((b) => cardOf(b.ref)).find((card) => card != null && hasStatus(card)) ?? null : null);


  // MARK: Layout

  const isQuietMerge = (c: Commit) => c.parents.length > 1 && c.refs.length === 0;
  const isTall = (c: Commit) => c.id === WORKTREE_ID || !!c.stash || branchBadges(c.refs).length > 0;
  /** Commits collapsed: every branch on the row (not tags) is a card, with its last commit inside. */
  const hasCards = (c: Commit) => bare(c) && branchBadges(c.refs).some((b) => !isTag(b.ref));
  const heightOf = (c: Commit) => (isQuietMerge(c) ? QUIET : hasCards(c) ? CARD : isTall(c) || bare(c) ? ROW : LINE);
  const offsets = $derived.by(() => {
    const out = new Float64Array(commits.length + 1);
    commits.forEach((c, i) => (out[i + 1] = out[i] + heightOf(c)));
    return out;
  });

  let scrollTop = $state(0);
  let viewHeight = $state(600);
  let scroller: HTMLDivElement;
  /** First row whose bottom is below `y`. */
  function rowAt(y: number) {
    let lo = 0, hi = commits.length;
    while (lo < hi) {
      const m = (lo + hi) >> 1;
      if (offsets[m + 1] <= y) lo = m + 1;
      else hi = m;
    }
    return lo;
  }
  const start = $derived(Math.max(0, rowAt(scrollTop) - 5));
  const end = $derived(Math.min(commits.length, rowAt(scrollTop + viewHeight) + 6));
  $effect(() => model.setViewEnd(end)); // keeps the pages it needs, loads the next one near the end

  const width = $derived(model.graphLanes * LANE + PAD * 2);
  // Collapsed: each row's graph only as wide as its own lanes, so the card sits right next to its line.
  const last = (lanes: (unknown | null)[]) => lanes.findLastIndex((l) => l != null);
  const widthOf = (i: number) => {
    if (!model.branchesOnly || model.focus) return width;
    const row = model.history.rows[i];
    return (Math.max(last(row.before), last(row.after), row.column) + 1) * LANE + PAD * 2;
  };
  /** Subject text tinted with its branch line's color, mixed with the foreground so it stays readable. */
  const tint = (i: number) => `color-mix(in oklab, ${laneColor(model.history.rows[i].color)} 28%, var(--foreground))`;

  // Reveal request (search, coming back to a repo): bring that row to the upper third, once.
  $effect(() => {
    if (!model.scrollTo || !scroller) return;
    const index = commits.findIndex((c) => c.id === model.scrollTo?.id);
    model.takeScrollRequest();
    // The list may have just mounted: wait a frame so it has its real height to scroll in.
    if (index >= 0) requestAnimationFrame(() => (scroller.scrollTop = Math.max(0, offsets[index] - viewHeight / 3)));
  });

  // Lineage spotlight: hovering a branch's card or badge lights its whole line and fades the other lines.
  let spot = $state<number | null>(null);
  // "N commits ›" opens the focus view; closing it comes back to the same scroll position.
  let beforeFocus: number | null = null;
  $effect(() => {
    if (model.focus || model.isLoading || beforeFocus == null || !scroller) return;
    const y = beforeFocus;
    beforeFocus = null;
    requestAnimationFrame(() => (scroller.scrollTop = y));
  });
  async function openFocus(ref: string) {
    beforeFocus = scroller.scrollTop;
    const base = model.history.base;
    // The base focused on its own: its line, with nothing to compare it against.
    await model.setFocus(ref, base && localName(base) === localName(ref) ? null : base);
    scroller.scrollTop = 0;
  }

  function scrollToRow(i: number) {
    if (offsets[i] < scroller.scrollTop) scroller.scrollTop = offsets[i];
    else if (offsets[i + 1] > scroller.scrollTop + viewHeight) scroller.scrollTop = offsets[i + 1] - viewHeight;
  }

  /** ↑/↓ move the selection. */
  function keydown(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const next = model.selectedIndex + (e.key === "ArrowDown" ? 1 : -1);
    if (model.selectedIndex < 0 || !commits[next]) return;
    e.preventDefault();
    model.select(commits[next].id);
    scrollToRow(next);
  }

  /** Repo, branch and hash: enough for an agent with git access, it can `git show` the rest. The branch: the one given
   *  (a clicked pill), else one pointing at it, else one containing it. */
  async function metadata(c: Commit, branch?: string) {
    const name = branch ?? (branchOf(c) ? refName(branchOf(c)!.ref) : (await api.commitPlaces(model.repo!, c.id))[0]?.name);
    return [`Repo: ${model.repo}`, name ? `Branch: ${name}` : null, `Commit: ${c.id}`].filter((line) => line != null).join("\n");
  }

  /** The uncommitted row for an AI agent: where, on which branch, how much, and the commands that show it all. */
  function uncommitted(c: Commit) {
    const branch = model.history.current;
    return [`Repo: ${model.repo}`, `Branch: ${branch ?? "(detached HEAD)"}`, `Uncommitted changes: ${plural(c.stat?.files ?? 0, "file")}, not committed yet`,
      "See them with: git status, git diff HEAD (staged and unstaged together)"].join("\n");
  }

  /** A pill or card: its branch menu right under it, or closed if it was already open for it. */
  function openBranchMenu(e: MouseEvent, ref: string, commit: Commit) {
    e.stopPropagation();
    const name = refName(ref);
    if (menu?.kind === "branch" && menu.name === name && menu.commit.id === commit.id) return void (menu = null);
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { kind: "branch", name, commit, x: r.left, y: r.bottom + 4 };
  }

  function rowMenu(e: MouseEvent, commit: Commit) {
    e.preventDefault();
    if (commit.stash) return void (menu = { kind: "stash", commit, x: e.clientX, y: e.clientY });
    if (commit.id === WORKTREE_ID) return void (menu = { kind: "worktree", commit, x: e.clientX, y: e.clientY });
    // A row with a branch: the branch menu (same as clicking its badge); a plain commit: the commit menu.
    const branch = branchOf(commit);
    menu = branch ? { kind: "branch", name: refName(branch.ref), commit, x: e.clientX, y: e.clientY } : { kind: "commit", commit, x: e.clientX, y: e.clientY };
  }
</script>

<div bind:this={scroller} bind:clientHeight={viewHeight} onscroll={() => (scrollTop = scroller.scrollTop)} onkeydown={keydown}
  tabindex="0" role="listbox" id="commit-table" class="relative h-full overflow-auto outline-none">
  <div style:height="{offsets[commits.length]}px" class="relative">
    {#each commits.slice(start, end) as commit, k (commit.id)}
      {@const i = start + k}
      {@const selected = commit.id === model.selectedId}
      <div class="row absolute inset-x-0 flex" class:selected class:stash={!!commit.stash} style:top="{offsets[i]}px" style:height="{heightOf(commit)}px"
        role="option" aria-selected={selected} tabindex="-1" id="commit-row-{commit.id}"
        onclick={() => model.select(selected ? null : commit.id)} onkeydown={(e) => e.key === "Enter" && model.select(commit.id)}
        oncontextmenu={(e) => rowMenu(e, commit)}>
        <div class="shrink-0" style:width="{widthOf(i)}px">
          <GraphCell index={i} row={model.history.rows[i]} height={heightOf(commit)} width={widthOf(i)}
            isWorktree={commit.id === WORKTREE_ID} isStash={!!commit.stash} isMerge={commit.parents.length > 1} isHead={commit.refs.some(isHead)}
            names={model.lineNames} grey={model.branchesOnly && !model.focus} {spot} hidden={(collapsedOf(commit)?.firstParentCount ?? 1) - 1} />
        </div>
        {#if isQuietMerge(commit)}
          <div class="flex min-w-0 items-center px-2 text-[12px] text-tertiary opacity-70"><span class="truncate">{commit.subject}</span></div>
        {:else if !isTall(commit)}
          <div class="flex min-w-0 flex-1 items-center gap-2.5 px-2 text-[12.5px] whitespace-nowrap" class:opacity-55={commit.parents.length > 1}>
            <span class="shrink-0 text-tertiary" title={new Date(commit.date * 1000).toLocaleString()}>{when(commit.date)}</span>
            <span class="min-w-0 flex-1 truncate" style:color={tint(i)} title={commit.subject}>{commit.subject}</span>
            <span class="max-w-[35%] shrink-0 truncate text-tertiary" title={commit.author}>{commit.author}</span>
          </div>
        {:else}
          <div class="flex min-w-0 flex-1 flex-col justify-center gap-[5px] px-2" class:opacity-55={commit.parents.length > 1 && !bare(commit)}>
            {#if commit.id === WORKTREE_ID}
              <div class="text-[13.5px] font-semibold">Uncommitted changes</div>
            {:else if commit.stash}
              <!-- Right-click (or the row's menu) applies, pops or drops it. -->
              {@const shelved = commit.stash.shelved}
              <div class="flex min-w-0 items-center gap-1.5 overflow-hidden whitespace-nowrap text-[13px]">
                <Archive size={13} class="shrink-0 text-amber-400" />
                <span class="font-semibold text-amber-400">{shelved ? "WIP saved" : "Stash"}</span>
                <span class="truncate text-muted-foreground">{shelved ? `from ${shelved}` : commit.subject}</span>
                <span class="shrink-0 text-[12.5px] text-tertiary" title={new Date(commit.date * 1000).toLocaleString()}>· saved {when(commit.date)}</span>
              </div>
              <div class="truncate text-[12px] text-tertiary">{subject(commit)} · {shelved ? `comes back when you check out ${shelved}` : "right-click to apply or drop it"}</div>
            {:else}
              <!-- Branches on the left; date and author on the right edge. -->
              <div class="flex min-w-0 items-center gap-1.5 overflow-hidden whitespace-nowrap">
                {#each branchBadges(commit.refs) as badge (badge.ref)}
                  {#if bare(commit) && !isTag(badge.ref)}
                    {@render branchCard(badge, commit, i)}
                  {:else}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <span class="contents" onmouseenter={() => { if (!isTag(badge.ref)) spot = model.history.rows[i].color; }} onmouseleave={() => (spot = null)}>
                      <RefBadge ref={badge.ref} isSynced={badge.isSynced} color={laneColor(model.history.rows[i].color)}
                        onclick={!isTag(badge.ref) ? (e) => openBranchMenu(e, badge.ref, commit) : undefined}
                        oncontextmenu={!isTag(badge.ref) ? (e) => { e.preventDefault(); openBranchMenu(e, badge.ref, commit); } : undefined} />
                    </span>
                  {/if}
                {/each}
                {#if !hasCards(commit)}<!-- a card carries its own date and author -->
                  <span class="meta-right ml-auto shrink-0 pl-2 text-[12.5px] text-tertiary" title={new Date(commit.date * 1000).toLocaleString()}>{when(commit.date)}</span>
                  <span class="meta-right author truncate text-[12.5px] text-tertiary" title={commit.author}>· {commit.author}</span>
                {/if}
              </div>
            {/if}
            {#if !commit.stash && !bare(commit)}<div class="truncate text-[12.5px]" style:color={tint(i)}>{subject(commit)}</div>{/if}
          </div>
        {/if}
      </div>
    {/each}
  </div>
</div>

<!-- Commits collapsed: a branch as a full-width row. Left: name (folder muted), its last commit, where it is as stacked
     ticks. Right: its next step as one button (the dry run's result on the reserved line above), then Focus and ⋯.
     Nothing in the flow changes the row's height. -->
{#snippet branchCard(badge: { ref: string; isSynced: boolean }, commit: Commit, i: number)}
  {@const own = cardOf(badge.ref)}
  {@const name = localName(refName(badge.ref))}
  {@const slash = name.lastIndexOf("/")}
  {@const head = isHead(badge.ref)}
  {@const merge = own ? mergeState(own) : null}
  {@const deploy = deployOf(commit.id)}
  {@const changed = head ? (worktree?.stat?.files ?? 0) : 0}
  <!-- Merged everywhere: being behind the base doesn't matter any more (no Unsynced, no bringing it in). -->
  {@const behind = merge?.kind === "done" ? 0 : (own?.behindBase ?? 0)}
  {@const next = nextOf(own, badge.ref, changed, behind, merge)}
  {@const stop = (action: () => unknown) => (e: MouseEvent) => { e.stopPropagation(); action(); }}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <!-- The row's body opens its menu; every button inside does its own thing (and stops the click). -->
  <div class="bcard" id="branch-card-row-{name}" onclick={(e) => openBranchMenu(e, badge.ref, commit)} onmouseenter={() => (spot = model.history.rows[i].color)}
    onmouseleave={() => (spot = null)} oncontextmenu={(e) => { e.preventDefault(); openBranchMenu(e, badge.ref, commit); }} class:head
    style:--lane={laneColor(model.history.rows[i].color)} aria-busy={isPending(badge.ref)}>
    <span class="lane"></span>
    <div class="txt">
      <span class="nm" title={head ? `${name}\nChecked out: your working copy is on this branch` : name}>
        <span class="leaf">{name.slice(slash + 1)}</span><span class="dir font-mono">{name.slice(0, slash + 1)}</span>
        {#if head}<span class="sr-only">checked out</span>{/if}
        {#if github.pullRequests[name]}<PrBadge pr={github.pullRequests[name]} id="branch-pr-{name}" />{/if}
        {#if deploy}<DeployStatus {deploy} id="branch-deploy-{name}" />{/if}
      </span>
      <span class="sub1" title={`${commit.subject}\n${commit.author} · ${new Date(commit.date * 1000).toLocaleString()}`}>{commit.subject} · {commit.author} · {when(commit.date)}</span>
      <!-- Placeholder bar while its facts load. -->
      <ul class="ticks">
        {#if own}
          {#each ticksOf(own, changed, behind, merge) as tick (tick.label)}
            <li class="tick {tick.mark}" title={tick.tip}>{@render mark(tick.mark)}<span>{tick.label}</span></li>
          {/each}
        {:else if isPending(badge.ref)}<li><span class="skel"></span></li>{/if}
      </ul>
    </div>
    <div class="next">
      {#if next && "busy" in next}
        <div class="note"></div>
        <span class="pill busy" role="status"><LoaderCircle size={13} class="spin" />{next.busy}</span>
      {:else if next}
        <div class="note" aria-live="polite">
          {#if next.note}
            <span class="flex items-center gap-[5px]" title={next.note.tip}>{@render mark(next.note.ok ? "done" : "todo")}<span class:muted={!next.note.ok}>{next.note.text}</span>{#if next.note.how}<span class="muted">· {next.note.how}</span>{/if}</span>
          {/if}
        </div>
        <div class="main">
          {@render pill(next.main, `branch-next-${name}`)}
          {#if next.alt}{@render pill(next.alt, `branch-next-alt-${name}`)}{/if}
        </div>
      {/if}
    </div>
    <div class="icons">
      <button class="qicon" id="branch-focus-{name}" title="Focus: just this branch, its commits and where it merged" aria-label="Focus"
        onclick={stop(() => openFocus(refName(badge.ref)))}><Focus size={16} strokeWidth={1.75} /></button>
      <button class="qicon" id="branch-more-{name}" title="More: check out, pull, edit commits, copy…" aria-label="More"
        onclick={(e) => openBranchMenu(e, badge.ref, commit)}><Ellipsis size={16} strokeWidth={1.75} /></button>
    </div>
  </div>
{/snippet}

{#snippet pill(p: Pill, id: string)}
  <button class="pill" class:quiet={p.quiet} {id} title={p.tip} disabled={p.disabled} onclick={(e) => { e.stopPropagation(); p.run(); }}>{p.label}{#if p.arrow}<ArrowRight size={12} />{/if}</button>
{/snippet}

<!-- The ticks: done (green ✓), missing (dim –), out of sync with the base (red ✕). -->
{#snippet mark(kind: Tick["mark"])}
  <svg class="mk {kind}" width="11" height="11" viewBox="0 0 12 12" fill="none" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {#if kind === "done"}<path d="M2 6.4l2.6 2.6L10 3.4" stroke-width="2" />
    {:else if kind === "off"}<path d="M3.2 3.2l5.6 5.6M8.8 3.2l-5.6 5.6" stroke-width="1.8" />
    {:else}<path d="M3.5 6h5" stroke-width="1.6" />{/if}
  </svg>
{/snippet}

{#if menu?.kind === "branch"}
  {@const { name, commit } = menu}
  <ContextMenu x={menu.x} y={menu.y} id="branch-pill-menu" class="branch-menu" onclose={() => (menu = null)}>
    <BranchActions {name} local={localName(name)} hash={commit.id} isBase={localName(name) === localName(model.history.base ?? "")} isCurrent={model.isCurrent(name)} canPush={unpushed(commit.refs).includes(name)} {model}
      dismiss={() => (menu = null)} onNewBranch={() => (dialog = { kind: "new", from: localName(name) })} onFocus={() => openFocus(name)}
      onEdit={() => (dialog = { kind: "edit", from: localName(name) })} />
  </ContextMenu>
{:else if menu?.kind === "stash"}
  {@const stash = menu.commit}
  {@const done = (action: () => void) => () => { menu = null; action(); }}
  <ContextMenu x={menu.x} y={menu.y} id="stash-context-menu" class="w-[320px]" onclose={() => (menu = null)}>
    <ActionRow title="Apply" detail="Put its changes back in your files, and keep it saved" icon={ArchiveRestore} color="#2fc4b2" id="stash-menu-apply"
      disabled={model.isSyncing} onclick={done(() => model.applyStash(stash, false))} />
    <ActionRow title="Pop" detail="Put its changes back, then drop it" icon={PackageOpen} color="#4f8cff" id="stash-menu-pop"
      disabled={model.isSyncing} onclick={done(() => model.applyStash(stash, true))} />
    <ActionRow title="Drop" detail="Delete it (Undo from Logs puts it back)" icon={Trash2} color="#f43f5e" id="stash-menu-drop"
      disabled={model.isSyncing} onclick={done(() => model.dropStash(stash))} />
  </ContextMenu>
{:else if menu?.kind === "worktree"}
  {@const c = menu.commit}
  <ContextMenu x={menu.x} y={menu.y} id="worktree-context-menu" class="w-[320px]" onclose={() => (menu = null)}>
    <ActionRow title={flash.copied === "uncommitted" ? "Copied ✓" : "Copy context for AI"} icon={Sparkles} color="#a78bfa" id="worktree-menu-copy-ai" onclick={() => copy("uncommitted", uncommitted(c))}
      detail="Repo, branch and how to see these changes: paste it in your agent"
      example={'paste it in Claude Code and ask "review these changes before I commit".'} />
    <ActionRow title="Commit…" detail="Open the commit form, on the right" icon={GitCommitHorizontal} color="#4f8cff" id="worktree-menu-commit"
      onclick={() => { menu = null; model.select(c.id); }} />
  </ContextMenu>
{:else if menu?.kind === "commit"}
  {@const c = menu.commit}
  <ContextMenu x={menu.x} y={menu.y} id="commit-context-menu" class="w-[320px]" onclose={() => (menu = null)}>
    <ActionRow title={flash.copied === "metadata" ? "Copied ✓" : "Copy metadata for AI"} icon={Sparkles} color="#a78bfa" id="commit-menu-copy-metadata" onclick={() => copy("metadata", metadata(c))}
      detail="Repo, branch and commit hash: enough for an agent with git to look at it itself"
      example={'paste it in Claude Code and ask "why did this break the build?": it runs git show by itself.'} />
    <ActionRow title={flash.copied === "hash" ? "Copied ✓" : "Copy hash"} icon={Copy} grey id="commit-menu-copy-hash" onclick={() => copy("hash", c.id)} detail={c.id.slice(0, 7)} />
  </ContextMenu>
{/if}

{#if dialog}
  {@const close = () => (dialog = null)}
  <Modal id="branch-dialog" onclose={close} class="dialog-panel">
    {#if dialog.kind === "new"}<StartFeature {model} from={dialog.from} dismiss={close} />
    {:else if dialog.kind === "edit"}<EditCommits {model} branch={dialog.from} dismiss={close} />
    {:else if dialog.kind === "update"}<UpdatePanel card={dialog.card} {model} dismiss={close} />
    {:else}<DeleteBranch {model} branch={dialog.card.local} dismiss={close} />
    {/if}
  </Modal>
{/if}

<style>
  /* Commits collapsed: the branch as a full-width row on the list's own background, hairline below; no lane tint.
     Grid: name, commit and ticks | next step | Focus, ⋯. The checked-out one is solid neon with dark ink. */
  .bcard {
    --neon: oklch(0.89 0.235 150); --neon-ink: oklch(0.16 0.03 150);
    --done: oklch(0.58 0.17 150); --off: oklch(0.58 0.2 25); /* light theme: the neon and red would wash out on white */
    display: grid; flex: 1; grid-template-columns: auto minmax(0, 1fr) auto auto; align-items: center; gap: 0 6px; min-width: 0; height: 84px;
    padding: 0 8px 0 14px; color: var(--foreground); box-shadow: inset 0 -1px 0 var(--border);
  }
  @media (prefers-color-scheme: dark) { .bcard { --done: var(--neon); --off: oklch(0.68 0.2 25); box-shadow: inset 0 -1px 0 oklch(1 0 0 / 0.07); } }
  .bcard:hover { background: color-mix(in oklab, var(--foreground) 4%, transparent); }
  .lane { align-self: start; width: 7px; height: 7px; margin: 11px 4px 0 0; border-radius: 50%; background: color-mix(in oklab, var(--lane) 70%, var(--tertiary)); }
  .txt { display: flex; flex-direction: column; min-width: 0; margin-right: 14px; }
  .nm { display: flex; align-items: center; gap: 8px; min-width: 0; height: 22px; overflow: hidden; } /* 22: a PR chip fits */
  .nm .leaf { flex: 0 1 auto; min-width: 0; overflow: hidden; font-size: 13.5px; font-weight: 600; letter-spacing: -0.012em; white-space: nowrap; text-overflow: ellipsis; }
  /* The folder gives way first: it only takes what the name leaves. */
  .nm .dir { flex: 0 100 auto; min-width: 0; overflow: hidden; font-size: 11px; color: var(--muted-foreground); white-space: nowrap; text-overflow: ellipsis; }
  .sub1 { overflow: hidden; font-size: 12px; line-height: 16px; color: var(--muted-foreground); white-space: nowrap; text-overflow: ellipsis; }
  /* Up to 3 lines, their height always reserved. */
  .ticks { display: flex; flex-direction: column; height: 36px; margin-top: 4px; white-space: nowrap; }
  .tick { display: flex; align-items: center; gap: 5px; font-size: 11px; line-height: 12px; }
  .tick.done { color: var(--foreground); }
  .tick:not(.done), .muted { color: var(--muted-foreground); }
  .mk { flex: none; width: 10px; height: 10px; }
  .mk.done path { stroke: var(--done); }
  .mk.todo path { stroke: var(--tertiary); }
  .mk.off path { stroke: var(--off); }
  /* Next step: a 16px result line always reserved above the button, so the row never jumps. */
  .next { display: flex; flex-direction: column; align-items: flex-end; gap: 3px; min-width: 0; }
  .note { display: flex; align-items: center; height: 16px; font-size: 11.5px; white-space: nowrap; }
  .main { display: flex; align-items: center; gap: 8px; }
  /* Translucent wash, a step stronger than Focus/⋯: the foreground at 12% (white on dark, black on light). */
  .pill { display: inline-flex; align-items: center; gap: 6px; height: 32px; padding: 0 12px 0 14px; border-radius: 12px; font-size: 12.5px; font-weight: 600; white-space: nowrap;
    color: var(--foreground); background: color-mix(in oklab, var(--foreground) 12%, transparent); }
  .pill :global(svg) { opacity: 0.75; }
  .pill:hover:not(:disabled) { background: color-mix(in oklab, var(--foreground) 20%, transparent); }
  .pill.quiet { font-weight: 500; background: color-mix(in oklab, var(--foreground) 6%, transparent); }
  .pill.quiet:hover:not(:disabled) { background: color-mix(in oklab, var(--foreground) 12%, transparent); }
  .pill:disabled { color: var(--tertiary); background: color-mix(in oklab, var(--foreground) 5%, transparent); cursor: not-allowed; }
  .pill.busy { gap: 7px; font-weight: 500; color: var(--muted-foreground); background: transparent; cursor: default; }
  /* Focus / ⋯: same wash and radius, square, weaker at rest; bottom-aligned with the button (past its result line). */
  .icons { display: flex; gap: 6px; margin-top: 19px; }
  .qicon { display: inline-grid; place-items: center; width: 32px; height: 32px; border-radius: 12px; color: var(--muted-foreground); background: color-mix(in oklab, var(--foreground) 6%, transparent); }
  .qicon:hover { color: var(--foreground); background: color-mix(in oklab, var(--foreground) 12%, transparent); }
  .bcard:not(.head) .qicon { opacity: 0; }
  .bcard:not(.head):is(:hover, :focus-within) .qicon { opacity: 1; }
  @media (hover: none) { .bcard:not(.head) .qicon { opacity: 1; } }
  .pill:focus-visible, .qicon:focus-visible { outline: 2px solid var(--foreground); outline-offset: 2px; }
  @media (prefers-reduced-motion: no-preference) {
    .bcard { transition: background-color 0.2s var(--ease); }
    .pill, .qicon { transition: background-color 0.2s var(--ease), color 0.2s var(--ease), opacity 0.15s var(--ease), transform 0.2s var(--ease); }
    .pill:active:not(:disabled, .busy), .qicon:active { transform: scale(0.96); }
    .pill :global(.spin) { animation: spin 0.8s linear infinite; }
  }
  @keyframes spin { to { transform: rotate(360deg); } }
  /* Checked out: the whole row in neon, everything on it in dark ink; washes turn black. */
  .bcard.head { --ink2: color-mix(in oklab, var(--neon-ink) 78%, var(--neon)); --ink3: color-mix(in oklab, var(--neon-ink) 55%, var(--neon));
    color: var(--neon-ink); background: var(--neon); border-radius: 10px; box-shadow: none; }
  .bcard.head:hover { background: color-mix(in oklab, var(--neon) 92%, black); }
  .bcard.head .lane { background: var(--neon-ink); }
  .bcard.head :is(.nm .dir, .sub1, .tick:not(.done), .muted) { color: var(--ink2); }
  .bcard.head .tick.done { color: var(--neon-ink); }
  .bcard.head .mk.done path { stroke: var(--neon-ink); }
  .bcard.head .mk.todo path { stroke: var(--ink3); }
  .bcard.head .mk.off path { stroke: oklch(0.42 0.17 25); }
  .bcard.head .pill { color: var(--neon-ink); background: rgb(0 0 0 / 0.12); }
  .bcard.head .pill:hover:not(:disabled) { background: rgb(0 0 0 / 0.2); }
  .bcard.head .pill.quiet { background: rgb(0 0 0 / 0.06); }
  .bcard.head .pill:disabled { color: var(--ink3); background: rgb(0 0 0 / 0.05); }
  .bcard.head .pill.busy { color: var(--neon-ink); background: transparent; }
  .bcard.head .qicon { color: var(--neon-ink); background: rgb(0 0 0 / 0.06); }
  .bcard.head .qicon:hover { background: rgb(0 0 0 / 0.12); }
  .bcard.head :focus-visible { outline-color: var(--neon-ink); }
  .bcard.head ::selection { color: var(--neon); background: var(--neon-ink); }
  :global(.branch-menu) { padding: 10px; border-radius: 14px; } /* BranchActions sets its own width */
  .skel { display: inline-block; width: 34px; height: 9px; border-radius: 999px; background: oklch(0.5 0 0 / 0.16); animation: skel 1.2s ease-in-out infinite; }
  @keyframes skel { 50% { opacity: 0.45; } }
  @media (prefers-reduced-motion: reduce) { .skel { animation: none; } }
  .row { transition: background-color 0.15s ease; }
  .row.stash { background: color-mix(in oklab, oklch(0.8 0.15 75) 7%, transparent); }
  .row:hover { background: color-mix(in oklab, var(--quinary) 50%, transparent); }
  .row.selected { background: var(--quinary); } /* faint tint instead of the strong system blue */
  :global(.dialog-panel) { padding: 10px; border-radius: 12px; }
</style>
