<!-- Virtualized commit list: only the rows on screen are in the DOM. Rows touch so the graph lines stay continuous. -->
<script lang="ts">
  import { Archive, ArchiveRestore, ArrowRight, Copy, GitCommitHorizontal, GitMerge, LoaderCircle, PackageOpen, Sparkles, Trash2 } from "@lucide/svelte";
  import { api, WORKTREE_ID, type Advice, type Card, type Commit, type GitopsDeploy, type GithubStatus } from "$lib/api";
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
  const GAP = 18; // Commits collapsed: air between branch cards, inside each slot (9px above and below) so offsets and the graph's node stay centered
  const CARD = 122 + GAP; // Commits collapsed: a row with branch rows (name, last commit, ticks, N commits | ⋯); the card itself is 122px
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

  // Deploys through a sibling GitOps repo (none: nothing comes back): asked for the cards already in the base, once
  // per history load, after their facts arrive.
  let deploys = $state.raw(new Map<string, GitopsDeploy["envs"]>());
  let deploysAsked: { for: unknown; refs: Set<string> } = { for: null, refs: new Set() };
  $effect(() => {
    void model.repo;
    deploys = new Map();
  });
  $effect(() => {
    const loaded = commits, repo = model.repo, base = model.history.base;
    if (!repo || !base) return;
    if (deploysAsked.for !== loaded) deploysAsked = { for: loaded, refs: new Set() };
    const refs = [...cards.values()].filter((c) => inBase(c) && !deploysAsked.refs.has(c.ref)).map((c) => c.ref);
    if (!refs.length) return;
    refs.forEach((ref) => deploysAsked.refs.add(ref));
    api.gitopsStatus(repo, refs, base).then((found) => {
      if (model.repo !== repo) return;
      const next = new Map(deploys);
      for (const d of found) next.set(d.ref, d.envs);
      deploys = next;
    }, () => {});
  });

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

  /** Its work is already in a target (the base, qa…), however it got there: then pushing it or bringing the base in no
   *  longer applies, even with the upstream gone after a squash merge (every commit then counts as unpushed). */
  const landed = (card: Card) => card.promotion.some(([, missing, how]) => missing === 0 && how !== "");
  const VIA: Record<string, string> = { squashed: "via squash", "cherry-picked": "via rebase" };
  /** How it landed in the base, in a word ("Merged into main · squash #872"). */
  const KIND: Record<string, string> = { merged: "merge", "fast-forwarded": "fast-forward", "cherry-picked": "rebase", squashed: "squash" };
  /** How its work got into the base, once it's all there; null until then. */
  const inBase = (card: Card | null) =>
    card?.promotion.find(([t, missing, how]) => missing === 0 && how !== "" && localName(t) === localName(model.history.base ?? ""))?.[2] ?? null;
  /** The furthest stage past the base, from its deploys: production when every app it touched there has it, partly
   *  when some; else the other environment (QA) the same way; null: just merged (or no GitOps repo). Partly names the
   *  first app still missing. */
  function stageOf(envs: GitopsDeploy["envs"] | undefined): { tone: "qa" | "prod"; text: string; missing?: string } | null {
    const prod = envs?.find((e) => /^prod/.test(e[0])), other = envs?.find((e) => !/^prod/.test(e[0]));
    const name = (env: string) => (env.length <= 3 ? env.toUpperCase() : env);
    if (prod && prod[1] === prod[2]) return { tone: "prod", text: `Live in ${prod[0]}` };
    if (prod && prod[1] > 0) return { tone: "prod", text: `Partly in ${prod[0]}`, missing: prod[3][0] };
    if (other && other[1] === other[2]) return { tone: "qa", text: `In ${name(other[0])}` };
    if (other && other[1] > 0) return { tone: "qa", text: `Partly in ${name(other[0])}`, missing: other[3][0] };
    return null;
  }

  /** Only branches with something to say get status icons. */
  const hasStatus = (card: Card) => card.firstParentCount > 0 || card.behindBase > 0 || mergeState(card) != null;

  // MARK: Branch rows: the next step (the first one missing), with a dry run before bringing the base in.

  /** A step running on a row (its spinner text), or a dry run's result: kept while the branch is as far behind as when
   *  it was checked, so a base that moved asks again. */
  type Flow = { phase: "busy"; text: string; at: Step } | { phase: "checked"; behind: number; advice: Advice };
  let flows = $state<Record<string, Flow>>({});
  $effect(() => {
    void model.repo;
    flows = {}; // another repo: no dry run of the previous one's
  });
  async function track(local: string, text: string, at: Step, work: () => Promise<unknown>) {
    flows[local] = { phase: "busy", text, at };
    try { await work(); } finally { delete flows[local]; }
  }
  async function checkConflicts(card: Card, behind: number) {
    const repo = model.repo, base = model.history.base;
    if (!repo || !base) return;
    flows[card.local] = { phase: "busy", text: `Checking against ${localName(base)}…`, at: "sync" };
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
    await track(card.local, method === "merge" ? `Merging ${base}…` : `Rebasing onto ${base}…`, "sync", () => model.updateFromParent(card, method));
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
    await track(card.local, `Merging ${localName(model.history.base ?? "")}…`, "sync", () => model.updateFromParent(card, "merge"));
  }

  type Pill = { label: string; tip: string; run: () => unknown; disabled?: boolean; quiet?: boolean; arrow?: boolean };
  /** The tick a next step sits on (none: Check out, on a line of its own under the ticks). */
  type Step = "commit" | "push" | "sync" | "where";
  type Next = { busy: string; at: Step } | { at?: Step; note?: { ok: boolean; text: string; how?: string; tip?: string }; main: Pill; alt?: Pill } | null;
  /** The row's one action, the first step missing: Commit → Push → bring the base in (dry run first) → Delete once
   *  merged everywhere. Nothing when only merging into the base or environments is left (that's a PR, on GitHub).
   *  Labels without counts: the tick next to it says what, the tooltip says how many. */
  function nextOf(card: Card | null, ref: string, changed: number, behind: number, merge: MergeState): Next {
    const flow = card ? flows[card.local] : undefined;
    if (flow?.phase === "busy") return { busy: flow.text, at: flow.at };
    if (isRemote(ref)) return { main: { label: "Check out", tip: "Only on the server\nCreates it here from origin and switches to it", arrow: true, run: () => model.checkout(refName(ref)) } };
    if (changed) return { at: "commit", main: { label: "Commit", tip: `${plural(changed, "changed file")} not committed${edited(worktree!.date)}\nOpens the commit form on the uncommitted row`, arrow: true, run: () => model.select(WORKTREE_ID) } };
    if (!card) return null;
    if (card.unpushed && !landed(card)) return { at: "push", main: { label: "Push", disabled: model.isSyncing, arrow: true,
      tip: `${plural(card.unpushed, "commit")} not pushed yet${card.hasUpstream ? "" : ": the branch was never pushed"}\nSends them to origin, without switching`,
      run: () => track(card.local, `Pushing ${card.unpushed}…`, "push", () => model.push(card.local)) } };
    if (behind && !landed(card)) {
      const base = localName(model.history.base ?? "main");
      const why = `${plural(behind, "commit")} on ${base} this branch doesn't have`;
      if (flow?.phase !== "checked" || flow.behind !== behind) return { at: "sync", main: { label: "Check conflicts", disabled: model.isSyncing, arrow: true,
        tip: `${why}\nDry run in memory: would bringing ${base} in conflict? Changes nothing`, run: () => checkConflicts(card, behind) } };
      const advice = flow.advice;
      if (conflicts(advice)) {
        const files = advice.mergeConflicts;
        return { at: "sync", note: { ok: false, text: files.length ? `${plural(files.length, "file")} conflict` : "Conflicts", tip: files.join("\n") || advice.reason },
          main: { label: "Bring in & resolve", quiet: true, disabled: model.isSyncing, arrow: true, run: () => bringInAndResolve(card),
            tip: `${why}\n${model.isCurrent(card.local) ? "" : `Checks out ${card.local}, then `}merges ${base} and stops in the resolver` } };
      }
      const note = { ok: true, text: "No conflicts", how: advice.recommended ? METHOD[advice.recommended] : undefined, tip: advice.reason };
      // Uncommitted changes in the way (advice.rs leaves nothing recommended): commit them first.
      if (!advice.recommended) return { at: "sync", note, main: { label: "Bring in", disabled: true, arrow: true, tip: `${why}\n${advice.reason}`, run: () => {} },
        alt: { label: "Commit first", quiet: true, tip: "Opens the commit form on the uncommitted row", run: () => model.select(WORKTREE_ID) } };
      const rewrites = advice.pushed && advice.recommended !== "merge";
      return { at: "sync", note, main: { label: "Bring in", disabled: model.isSyncing, arrow: true, run: () => bringIn(card, advice),
        tip: `${why}\n${advice.reason}\n${rewrites ? `Opens the update dialog: a ${METHOD[advice.recommended]} of a pushed branch needs a force push after` : `${advice.recommended === "merge" ? `Merges ${base} into ${card.local}` : `${METHOD[advice.recommended]} of ${card.local} onto ${base}`} (recommended)`}` } };
    }
    if (merge?.kind === "done") return { at: "where", main: { label: "Delete", tip: `In ${merge.done.join(", ")} · safe to delete\nChecks with the server, then shows the options`, run: () => (dialog = { kind: "delete", card }) } };
    return null;
  }

  /** `into`: in the base already, drawn as its furthest stage (see `stageOf`) with how it got there (and its pull request). */
  type Tick = { mark: "done" | "todo" | "off"; label: string; tip: string; step?: Step; into?: string; envs?: GitopsDeploy["envs"] };
  /** Where the branch is, never redundant: the chain Committed → Pushed → environments → base is one line, its first
   *  missing step (Committed or Pushed: the row shows only that step's button) or, all done, its furthest one (the base
   *  counts as past the environments); never a missing environment. Unsynced (red) only when behind the base. 1–2 lines. */
  function ticksOf(card: Card, changed: number, behind: number, merge: MergeState): Tick[] {
    const base = localName(model.history.base ?? "main");
    const out: Tick[] = [];
    if (changed) out.push({ mark: "todo", label: "Committed", tip: `${plural(changed, "changed file")} not committed`, step: "commit" });
    else if (card.unpushed && !landed(card)) out.push({ mark: "todo", label: "Pushed", tip: `${plural(card.unpushed, "commit")} only on this computer${card.hasUpstream ? "" : ": never pushed"}`, step: "push" });
    else {
      const furthest = merge?.done.includes(base) ? base : merge?.done.at(-1);
      // How it got there, per target (merged, squashed…), and what's still missing.
      const where = card.promotion.map(([t, missing, how]) => `${localName(t)}: ${missing ? `not yet (${plural(missing, "commit")})` : VIA[how] ?? (how || "in it")}`).join("\n");
      const how = inBase(card), pr = github.pullRequests[card.local];
      if (furthest === base && how) out.push({ mark: "done", label: `Merged into ${base}`, tip: where, step: "where", into: `${KIND[how]}${pr?.state === "merged" ? ` #${pr.number}` : ""}`, envs: deploys.get(card.ref) });
      else out.push(furthest ? { mark: "done", label: furthest, tip: where, step: "where" } : { mark: "done", label: "Pushed", tip: "Pushed: everything is on origin", step: "where" });
    }
    if (behind && !landed(card)) out.push({ mark: "off", label: "Unsynced", tip: `${plural(behind, "commit")} on ${base} this branch doesn't have`, step: "sync" });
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
  function openBranchMenu(e: MouseEvent | KeyboardEvent, ref: string, commit: Commit) {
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
      <div class="row absolute inset-x-0 flex" class:selected class:stash={!!commit.stash} class:cards={hasCards(commit)} style:top="{offsets[i]}px" style:height="{heightOf(commit)}px"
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
     ticks (the tick the next step resolves is its button; the dry run's result after it), "N commits" (Focus).
     Right: ⋯. Nothing in the flow changes the row's height. -->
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
  {@const ticks = own ? ticksOf(own, changed, behind, merge) : []}
  {@const stop = (action: () => unknown) => (e: MouseEvent) => { e.stopPropagation(); action(); }}
  <!-- The card opens its menu (click, Enter or Space); every button inside does its own thing (and stops the click). -->
  <div class="bcard" id="branch-card-row-{name}" role="button" tabindex="0" aria-label={`${name}: menu`}
    onclick={(e) => openBranchMenu(e, badge.ref, commit)}
    onkeydown={(e) => { if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return; e.preventDefault(); openBranchMenu(e, badge.ref, commit); }}
    onmouseenter={() => (spot = model.history.rows[i].color)}
    onmouseleave={() => (spot = null)} oncontextmenu={(e) => { e.preventDefault(); openBranchMenu(e, badge.ref, commit); }} class:head
    style:--lane={laneColor(model.history.rows[i].color)} style:--main={laneColor(0)} aria-busy={isPending(badge.ref)}>
    <div class="txt">
      <span class="nm">
        <span class="leaf">{name.slice(slash + 1)}</span><span class="dir font-mono">{name.slice(0, slash + 1)}</span>
        {#if github.pullRequests[name]}<PrBadge pr={github.pullRequests[name]} id="branch-pr-{name}" />{/if}
        {#if deploy}<DeployStatus {deploy} id="branch-deploy-{name}" />{/if}
      </span>
      <span class="sub1">{commit.subject} · {commit.author} · {when(commit.date)}</span>
      <!-- Where it is, on one line: the chain's tick, Unsynced, Check out (a placeholder bar while its facts load). The tick
           the next step resolves is itself the button; the others are plain text. -->
      <ul class="ticks">
        {#each ticks as tick (tick.label)}
          <li class="tick {tick.mark}">
            {#if next && next.at === tick.step}{@render step(next, name, tick)}
            {:else}<span class="tl">{@render face(tick)}</span>{/if}
          </li>
        {/each}
        {#if !own && isPending(badge.ref)}<li class="tick"><span class="skel"></span></li>{/if}
        <!-- No tick it resolves (Check out, or the facts still loading): named by its action. -->
        {#if next && !ticks.some((t) => t.step === next.at)}<li class="tick">{@render step(next, name, null)}</li>{/if}
      </ul>
      <!-- Focus: the branch's own commits, alone in the graph. -->
      <div class="tick commits"><button class="tl go" id="branch-focus-{name}"
        onclick={stop(() => openFocus(refName(badge.ref)))}>{@render stack()}<span>{own ? `See ${plural(own.firstParentCount, "commit")}` : "See commits"}</span><ArrowRight size={13} class="arw" /></button></div>
    </div>
    {#if head}<span class="here" id="branch-checked-out-{name}"><span class="pulse"></span>Checked out</span>{/if}
  </div>
{/snippet}

<!-- The next step on its tick's line: the tick as a button (or, with no tick, the action's name), its spinner while it
     runs, then the dry run's result. -->
{#snippet step(next: NonNullable<Next>, name: string, tick: Tick | null)}
  {#if "busy" in next}
    {#if tick}<span class="tl">{@render face(tick)}</span>{/if}
    <span class="busy" role="status"><LoaderCircle size={13} class="spin" />{next.busy}</span>
  {:else}
    <button class="tl go" id="branch-next-{name}" disabled={next.main.disabled} aria-label={tick ? `${tick.label}: ${next.main.label}` : next.main.label}
      onclick={(e) => { e.stopPropagation(); next.main.run(); }}>
      {#if tick}{@render face(tick)}{:else}<span>{next.main.label}</span>{/if}<ArrowRight size={13} class="arw" />
    </button>
    {#if next.alt}
      {@const alt = next.alt}
      <button class="tl go" id="branch-next-alt-{name}" disabled={alt.disabled} onclick={(e) => { e.stopPropagation(); alt.run(); }}><span>{alt.label}</span><ArrowRight size={13} class="arw" /></button>
    {/if}
    {#if next.note}
      <span class="note" role="status">{@render mark(next.note.ok ? "done" : "todo")}<span class:muted={!next.note.ok}>{next.note.text}</span>{#if next.note.how}<span class="muted">· {next.note.how}</span>{/if}</span>
    {/if}
  {/if}
{/snippet}

<!-- "See N commits": a branch's own line of commits, newest (top) filled; drawn like the lucide set (1.5 stroke, round caps). -->
{#snippet stack()}
  <svg class="stack" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">
    <circle cx="8" cy="2.75" r="1.75" fill="currentColor" /><path d="M8 4.5v1.75M8 9.75v1.75" /><circle cx="8" cy="8" r="1.75" /><circle cx="8" cy="13.25" r="1.75" />
  </svg>
{/snippet}

<!-- A tick's mark and label; in the base already: the merge glyph and "Merged into main" in main's blue, then how. -->
{#snippet face(tick: Tick)}
  {#if tick.into}
    <!-- Its furthest stage, by its icon's color: merged (blue merge), in QA (amber flask), live in prod (green signal). -->
    {@const stage = stageOf(tick.envs)}
    {#if !stage}<GitMerge size={14} strokeWidth={2} class="into-mk" /><span class="into">{tick.label}</span><span class="muted">· {tick.into}</span>
    {:else}
      <svg class="ico t-{stage.tone}" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        {#if stage.tone === "prod"}<path d="M4.9 19.1C1 15.2 1 8.8 4.9 4.9" /><path d="M7.8 16.2c-2.3-2.3-2.3-6.1 0-8.5" /><circle cx="12" cy="12" r="2" /><path d="M16.2 7.8c2.3 2.3 2.3 6.1 0 8.5" /><path d="M19.1 4.9C23 8.8 23 15.1 19.1 19" />
        {:else}<path d="M10 2v7.5a2 2 0 0 1-.2.9L4.7 20.5a1 1 0 0 0 .9 1.5h12.8a1 1 0 0 0 .9-1.5l-5.1-10.1a2 2 0 0 1-.2-.9V2" /><path d="M8.5 2h7" /><path d="M7 16h10" />{/if}
      </svg><span class="stage t-{stage.tone}">{stage.text}</span><span class="muted">· {stage.missing ? `${stage.missing} not yet` : tick.into}</span>
    {/if}
  {:else}{@render mark(tick.mark)}<span>{tick.label}</span>{/if}
{/snippet}

<!-- The ticks: done (green ✓), missing (dim –), out of sync with the base (red ✕). -->
{#snippet mark(kind: Tick["mark"])}
  <svg class="mk {kind}" width="13" height="13" viewBox="0 0 12 12" fill="none" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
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
  /* Commits collapsed: the branch as a big badge (122px: 14px padding around name, commit, the ticks' line and "N
     commits"; at most 720px wide; the slot adds the GAP around it), off the graph (14px here + the column's 8px padding)
     and the right edge. No border: frosted glass (backdrop blur) with a faint wash of its lane color over the app's glows
     and grain. Clicking it (or Enter/Space) opens its menu. The checked-out one stands out by difference (see below). */
  .bcard {
    --done: oklch(0.52 0.15 150); --off: oklch(0.55 0.2 25); /* light theme: the neon and red would wash out on white */
    position: relative; display: grid; flex: 1 1 auto; max-width: 720px; grid-template-columns: minmax(0, 1fr) auto; align-items: start; gap: 0 10px; min-width: 0;
    box-sizing: border-box; height: 122px; margin: 0 6px 0 14px; padding: 14px 14px 14px 14px; border-radius: 16px; color: var(--foreground);
    background: color-mix(in oklab, var(--lane) 4.5%, transparent);
    -webkit-backdrop-filter: blur(14px) saturate(1.3); backdrop-filter: blur(14px) saturate(1.3);
  }
  .bcard.bcard:active { transform: none; } /* app.css presses every [role=button]: a whole card would visibly shrink */
  .bcard:focus-visible { outline: 2px solid color-mix(in oklab, var(--lane) 60%, var(--foreground)); outline-offset: 2px; }
  @media (prefers-color-scheme: dark) { .bcard { --done: oklch(0.89 0.235 150); --off: oklch(0.7 0.19 25); } }
  .bcard:hover { background: color-mix(in oklab, var(--lane) 8%, transparent); }
  .row.selected .bcard:not(.head) { background: color-mix(in oklab, var(--lane) 11%, transparent); }
  .txt { display: flex; flex-direction: column; min-width: 0; }
  /* The name leads: bigger and heavier than anything else on the row. */
  .nm { display: flex; align-items: center; gap: 8px; min-width: 0; height: 24px; overflow: hidden; } /* 24: a PR chip fits */
  .nm .leaf { flex: 0 1 auto; min-width: 0; overflow: hidden; font-size: 15.5px; font-weight: 680; letter-spacing: -0.022em; white-space: nowrap; text-overflow: ellipsis; }
  /* The folder gives way first: it only takes what the name leaves. */
  .nm .dir { flex: 0 100 auto; min-width: 0; overflow: hidden; font-size: 11px; color: var(--muted-foreground); white-space: nowrap; text-overflow: ellipsis; }
  .sub1 { overflow: hidden; font-size: 12px; line-height: 16px; color: var(--muted-foreground); white-space: nowrap; text-overflow: ellipsis; }
  /* Where it is, one line of 18px (the chain's tick, Unsynced, Check out side by side, the dry run's result gives way
     first), then "N commits" 9px below: the card's fixed height holds exactly these. */
  .ticks { display: flex; gap: 18px; min-width: 0; height: 18px; margin-top: 8px; overflow: hidden; white-space: nowrap; }
  .tick { display: flex; flex: 0 1 auto; align-items: center; gap: 8px; min-width: 0; height: 18px; font-size: 13px; }
  .commits { margin-top: 9px; }
  .stack { flex: none; }
  .commits .go :global(.arw) { opacity: 0.6; transform: none; } /* here the arrow is part of the label: it only slides */
  .commits .go:is(:hover:not(:disabled), :focus-visible) :global(.arw) { opacity: 0.9; transform: translateX(2px); }
  .tl { display: flex; flex: none; align-items: center; gap: 6px; }
  .tick.done { color: var(--foreground); }
  .tick:not(.done), .muted { color: var(--muted-foreground); }
  .mk { flex: none; width: 13px; height: 13px; }
  .mk.done path { stroke: var(--done); }
  .mk.todo path { stroke: var(--tertiary); }
  .mk.off path { stroke: var(--off); }
  /* The dry run's result: gives way (ellipsis) before the button does. */
  .note { display: flex; align-items: center; gap: 5px; min-width: 0; overflow: hidden; font-size: 12.5px; color: var(--foreground); text-overflow: ellipsis; }
  /* A tick that does its step (and "N commits"): plain text at rest; on hover the text firms up (a hairline text-shadow
     of itself, ~500 to ~650 without reflowing) and an arrow slides in. No fill. The box overhangs its line (22px,
     negative margins) so the keyboard's focus ring has room while the text stays aligned with the plain lines. */
  .go { height: 22px; margin: -2px -8px; padding: 0 8px; border-radius: 999px; font: inherit; color: inherit; }
  .go :global(.arw) { flex: none; opacity: 0; transform: translateX(-3px); }
  .go:hover:not(:disabled) { text-shadow: 0 0 0.65px currentColor, 0 0 0.65px currentColor; }
  .go:is(:hover:not(:disabled), :focus-visible) :global(.arw) { opacity: 0.8; transform: none; }
  .go:disabled { color: var(--tertiary); cursor: not-allowed; }
  .busy { display: flex; align-items: center; gap: 6px; color: var(--muted-foreground); }
  .go:focus-visible { outline: 2px solid color-mix(in oklab, var(--lane) 60%, var(--foreground)); outline-offset: 1px; }
  @media (prefers-reduced-motion: no-preference) {
    .bcard { transition: background-color 0.2s var(--ease), box-shadow 0.2s var(--ease); }
    .go { transition: text-shadow 0.2s var(--ease); }
    .go :global(.arw) { transition: opacity 0.2s var(--ease), transform 0.2s var(--ease); }
    .busy :global(.spin) { animation: spin 0.8s linear infinite; }
  }
  @keyframes spin { to { transform: rotate(360deg); } }
  /* Checked out: it has to read at a glance, by difference with the others' 4.5% wash. A diagonal wash of its lane (rich
     top-left, softer bottom-right), the only card with a ring (1.5px), a lifted shadow and a faint 4px halo of its lane, a
     4px accent bar inside its leading edge. The name in the theme's strongest ink, the secondary text and dim marks tinted
     from the lane and lighter (grey would sink on the wash: ≥4.5:1 and ≥3:1 kept). */
  .bcard.head { --muted-foreground: color-mix(in oklab, var(--foreground) 80%, var(--lane)); --tertiary: color-mix(in oklab, var(--foreground) 58%, var(--lane));
    padding-left: 22px;
    background: linear-gradient(135deg, color-mix(in oklab, var(--lane) 40%, transparent), color-mix(in oklab, var(--lane) 26%, transparent));
    box-shadow: inset 0 0 0 1.5px color-mix(in oklab, var(--lane) 70%, transparent), 0 0 0 4px color-mix(in oklab, var(--lane) 10%, transparent),
      0 8px 28px -10px color-mix(in oklab, var(--lane) 70%, transparent); }
  .bcard.head:hover { background: linear-gradient(135deg, color-mix(in oklab, var(--lane) 44%, transparent), color-mix(in oklab, var(--lane) 30%, transparent)); }
  .bcard.head::before { content: ""; position: absolute; top: 14px; bottom: 14px; left: 8px; width: 4px; border-radius: 999px; pointer-events: none;
    background: linear-gradient(to bottom, var(--lane), color-mix(in oklab, var(--lane) 75%, transparent));
    box-shadow: 2px 0 10px -1px color-mix(in oklab, var(--lane) 55%, transparent); }
  .bcard.head .nm .leaf { font-weight: 720; color: oklch(0.12 0 0); }
  @media (prefers-color-scheme: dark) { .bcard.head .nm .leaf { color: oklch(1 0 0); } }
  /* "Checked out": a status, not a control, alone at the top right (centered on the name's line). Solid lane, near-black
     ink (the lanes are bright in both themes). A dot whose ring breathes out every 2s (still when motion is reduced). */
  .here { display: inline-flex; flex: none; align-items: center; gap: 7px; height: 22px; margin-top: 1px; padding: 0 10px 0 9px; border-radius: 999px;
    font-size: 11.5px; font-weight: 600; color: oklch(0.16 0 0); background: var(--lane); box-shadow: inset 0 1px 0 oklch(1 0 0 / 0.3); }
  .pulse { position: relative; flex: none; width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  @media (prefers-reduced-motion: no-preference) {
    .pulse::after { content: ""; position: absolute; inset: 0; border-radius: 50%; background: currentColor; animation: pulse 2s var(--ease) infinite; }
  }
  /* In the base already: the line's glyph and words in main's blue (mixed with the ink so it reads on any wash). */
  .into { font-weight: 600; color: color-mix(in oklab, var(--main) 70%, var(--foreground)); }
  .tl :global(.into-mk) { flex: none; color: var(--main); }
  /* Past the base: QA amber, prod green (as the mock), each mixed with the ink so the words hold 4.5:1 on any wash. */
  .bcard { --qa: oklch(0.68 0.15 70); --prod: oklch(0.55 0.15 150); }
  @media (prefers-color-scheme: dark) { .bcard { --qa: oklch(0.83 0.16 78); --prod: oklch(0.86 0.21 150); } }
  .stage { font-weight: 600; }
  .ico { flex: none; }
  .t-qa { color: color-mix(in oklab, var(--qa) 70%, oklch(0.2 0.05 60)); }
  .t-prod { color: color-mix(in oklab, var(--prod) 80%, var(--foreground)); }
  @media (prefers-color-scheme: dark) {
    .t-qa { color: color-mix(in oklab, var(--qa) 72%, var(--foreground)); }
    .t-prod { color: color-mix(in oklab, var(--prod) 72%, var(--foreground)); }
  }
  @keyframes pulse { from { transform: scale(1); opacity: 0.4; } 70%, to { transform: scale(2.6); opacity: 0; } }
  :global(.branch-menu) { padding: 10px; border-radius: 14px; } /* BranchActions sets its own width */
  .skel { display: inline-block; width: 34px; height: 9px; border-radius: 999px; background: oklch(0.5 0 0 / 0.16); animation: skel 1.2s ease-in-out infinite; }
  @keyframes skel { 50% { opacity: 0.45; } }
  @media (prefers-reduced-motion: reduce) { .skel { animation: none; } }
  .row { transition: background-color 0.15s ease; }
  .row.stash { background: color-mix(in oklab, oklch(0.8 0.15 75) 7%, transparent); }
  .row:hover { background: color-mix(in oklab, var(--quinary) 50%, transparent); }
  .row.selected { background: var(--quinary); } /* faint tint instead of the strong system blue */
  .row.cards, .row.cards:hover, .row.cards.selected { background: transparent; } /* a card row: its card shows hover and selection */
  :global(.dialog-panel) { padding: 10px; border-radius: 12px; }
</style>
