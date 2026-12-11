<script lang="ts">
  // Decorative git graph behind the whole app: a few trunk lanes that stay put, and branches that are born,
  // merge back and split off on long, out-of-step cycles so at most one or two move at a time.
  // "grow": draws out of its first point, then fades. "merge": draws until it joins another lane, then is reeled into that merge point.
  type Branch = { d: string; kind: "grow" | "merge"; seconds: number; delay: number; from?: [number, number]; to: [number, number] };

  const trunks = ["M840 0V1000", "M1060 0V1000", "M1240 0V1000", "M1420 0V1000"];
  const trunkNodes: [number, number, boolean][] = [[1060, 180, true], [1420, 300, true], [840, 640, false]]; // x, y, solid
  const branches: Branch[] = [
    { d: "M1240 260C1240 330 1330 330 1330 400V600", kind: "grow", seconds: 64, delay: -6, from: [1240, 260], to: [1330, 600] },
    { d: "M1150 60V430C1150 500 1240 500 1240 570", kind: "merge", seconds: 78, delay: -40, to: [1240, 570] },
    { d: "M1060 470C1060 540 960 540 960 610V880", kind: "grow", seconds: 86, delay: -58, from: [1060, 470], to: [960, 880] },
    { d: "M1420 620C1420 690 1520 690 1520 760V940", kind: "grow", seconds: 56, delay: -22, from: [1420, 620], to: [1520, 940] },
    { d: "M1330 690V800C1330 860 1420 850 1420 910", kind: "merge", seconds: 70, delay: -12, to: [1420, 910] },
  ];
</script>

<svg class="lanes" viewBox="0 0 1600 1000" preserveAspectRatio="xMaxYMid slice" aria-hidden="true" focusable="false">
  <defs>
    <linearGradient id="lanes-tint" gradientUnits="userSpaceOnUse" x1="800" y1="0" x2="1600" y2="1000">
      <stop offset="0" class="tint-a" /><stop offset="1" class="tint-b" />
    </linearGradient>
  </defs>
  {#each trunks as d}<path {d} class="trunk" pathLength="1" />{/each}
  {#each trunkNodes as [cx, cy, solid]}<circle {cx} {cy} r="4" class={solid ? "node" : "node hollow"} />{/each}
  {#each branches as b}
    <g style="--seconds: {b.seconds}s; --delay: {b.delay}s">
      <path d={b.d} class="branch {b.kind}" pathLength="1" />
      {#if b.from}<circle cx={b.from[0]} cy={b.from[1]} r="3.5" class="node start" />{/if}
      <circle cx={b.to[0]} cy={b.to[1]} r="4" class="node end {b.kind}" class:hollow={b.kind === "grow"} />
    </g>
  {/each}
</svg>

<style>
  /* Under the content, over the corner glows; fades out toward the top and bottom edges. Base ~5–6%, moving parts peak ~10%. */
  .lanes {
    position: fixed; inset: 0; width: 100%; height: 100%; z-index: -1; pointer-events: none;
    opacity: calc(var(--lanes) * 1.8);
    -webkit-mask-image: linear-gradient(to bottom, transparent, #000 18%, #000 82%, transparent);
    mask-image: linear-gradient(to bottom, transparent, #000 18%, #000 82%, transparent);
  }
  .tint-a { stop-color: var(--lane-a); }
  .tint-b { stop-color: var(--lane-b); }
  path { fill: none; stroke: url(#lanes-tint); stroke-width: 1.4; stroke-linecap: round; }
  .trunk { opacity: 0.55; }
  .branch { opacity: 0.55; stroke-dasharray: 1 1; stroke-dashoffset: 0; }
  .node { fill: url(#lanes-tint); opacity: 0.55; transform-box: fill-box; transform-origin: center; }
  .node.hollow { fill: none; stroke: url(#lanes-tint); stroke-width: 1.4; }

  /* Reduced motion keeps the composition above, fully drawn and still. */
  @media (prefers-reduced-motion: no-preference) {
    .branch, .node.start, .node.end { animation: var(--seconds) var(--delay) infinite both; }
    .branch.grow { animation-name: lane-grow; animation-timing-function: cubic-bezier(0.45, 0, 0.25, 1); }
    .branch.merge { animation-name: lane-merge; animation-timing-function: cubic-bezier(0.45, 0, 0.25, 1); }
    .node.start { animation-name: node-start; animation-timing-function: ease-out; }
    .node.end { animation-name: node-end; animation-timing-function: ease-out; }
    .node.end.merge { animation-name: node-merge; }
  }
  /* Draw in (0–18%) at full strength, settle to the base (30%), rest, then leave (62–75%), hidden until the next cycle. */
  @keyframes lane-grow {
    0% { stroke-dashoffset: 1; opacity: 1; }
    18% { stroke-dashoffset: 0; opacity: 1; }
    30%, 62% { stroke-dashoffset: 0; opacity: 0.55; }
    75%, 100% { stroke-dashoffset: 0; opacity: 0; }
  }
  /* Same draw-in, but it leaves by being reeled into the merge point instead of fading. */
  @keyframes lane-merge {
    0% { stroke-dashoffset: 1; opacity: 1; }
    18% { stroke-dashoffset: 0; opacity: 1; }
    30%, 62% { stroke-dashoffset: 0; opacity: 0.55; }
    78% { stroke-dashoffset: -1; opacity: 0.55; }
    100% { stroke-dashoffset: -1; opacity: 0; }
  }
  @keyframes node-start {
    0% { opacity: 0; transform: scale(0.4); }
    4% { opacity: 1; transform: scale(1); }
    30%, 62% { opacity: 0.55; transform: scale(1); }
    75%, 100% { opacity: 0; transform: scale(1); }
  }
  /* The merge node outlives the branch reeled into it, then fades. */
  @keyframes node-merge {
    0%, 16% { opacity: 0; transform: scale(0.4); }
    21% { opacity: 1; transform: scale(1); }
    30%, 78% { opacity: 0.55; transform: scale(1); }
    92%, 100% { opacity: 0; transform: scale(1); }
  }
  /* The tip node appears as the line reaches it, and goes with the branch. */
  @keyframes node-end {
    0%, 16% { opacity: 0; transform: scale(0.4); }
    21% { opacity: 1; transform: scale(1); }
    30%, 62% { opacity: 0.55; transform: scale(1); }
    78%, 100% { opacity: 0; transform: scale(1); }
  }
</style>
