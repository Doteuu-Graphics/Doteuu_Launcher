<script>
  // L0 UI spike: same screen as spikes/freya. Not product code.
  const nav = ["홈", "서버", "인스턴스", "콘텐츠"];
  const bottomNav = ["계정", "설정"];
  const servers = [
    { name: "도트 야생", sub: "Java 1.21.1 · Fabric", edition: "Java", players: "12 / 50" },
    { name: "도트 마을", sub: "Bedrock 1.26.66", edition: "Bedrock", players: "4 / 30" },
  ];

  // Motion test mode (?motion=1, set from DL_SPIKE_MOTION), same as the Freya spike.
  const motion = new URLSearchParams(location.search).has("motion");
  let page = $state(0);
  let job = $state({ kind: "idle", pct: 0 });
  let timer;

  function play() {
    if (job.kind === "running") return;
    job = { kind: "running", pct: 0 };
    clearInterval(timer);
    timer = setInterval(() => {
      const pct = job.pct + 1;
      if (pct >= 100) {
        clearInterval(timer);
        job = { kind: "done", pct: 100 };
      } else {
        job = { kind: "running", pct };
      }
    }, 60);
  }

  const status = $derived(
    job.kind === "idle"
      ? "대기 중"
      : job.kind === "running"
        ? `모드 ${Math.floor((job.pct * 30) / 100)}/30 받는 중 · 3.2MB/s`
        : "준비 완료 — 게임을 실행합니다",
  );
  const labels = [...nav, ...bottomNav];
</script>

<div class="shell" class:motion>
  <aside>
    <div class="brand">dot<i></i></div>
    <nav>
      {#each nav as name, i}
        <button class:active={page === i} onclick={() => (page = i)}>{name}</button>
      {/each}
    </nav>
    <nav class="bottom">
      {#each bottomNav as name, j}
        <button class:active={page === 4 + j} onclick={() => (page = 4 + j)}>{name}</button>
      {/each}
    </nav>
  </aside>

  <div class="main">
    {#if motion}<div class="motion-bg"></div>{/if}
    <main>
      <section class="hero">
        <div class="hero-text">
          <span class="muted small">최근 플레이</span>
          <h1>도트 야생</h1>
          <div class="chips">
            <span class="chip key">Java 1.21.1</span>
            <span class="chip">Fabric 0.16.9</span>
            <span class="chip">접속 12 / 50</span>
          </div>
        </div>
        <div class="hero-action"><button class="play" onclick={play}>▶&nbsp; 플레이</button></div>
      </section>

      <h2>서버</h2>
      <div class="cards">
        {#each servers as s}
          <article class="card">
            <span class="chip" class:key={s.edition === "Java"}>{s.edition}</span>
            <h3>{s.name}</h3>
            <span class="muted">{s.sub}</span>
            <span class="muted small">접속 {s.players}</span>
          </article>
        {/each}
        <button class="card add">+ 배포 주소 추가</button>
      </div>
      <p class="muted">선택한 메뉴: {labels[page]}</p>
    </main>

    <footer class="task">
      <div class="bar"><div class="fill" style:width="{job.pct}%"></div></div>
      <span class="muted status">{status}</span>
    </footer>
  </div>
</div>

<style>
  :global(:root) {
    --bg: #121411;
    --sidebar: #171a16;
    --surface: #1e221c;
    --surface-2: #282d25;
    --text: #ecede7;
    --muted: #a3a99c;
    --key: #8fc070;
    --key-soft: #26331e;
    --on-key: #141e0e;
  }
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: var(--bg);
    color: var(--text);
    font: 14px/1.5 "Segoe UI", "Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans KR", system-ui, sans-serif;
    user-select: none;
    overflow: hidden;
  }
  :global(#app) { height: 100%; }
  button { font: inherit; color: inherit; border: 0; background: none; cursor: pointer; text-align: left; }
  .shell { display: flex; height: 100%; }
  aside { width: 220px; background: var(--sidebar); padding: 22px 14px 18px; display: flex; flex-direction: column; box-sizing: border-box; }
  .brand { font-size: 24px; font-weight: 700; padding: 0 10px 22px; }
  .brand i { display: inline-block; width: 7px; height: 7px; border-radius: 50%; background: var(--key); margin-left: 2px; }
  nav { display: flex; flex-direction: column; gap: 4px; }
  nav:first-of-type { flex: 1; }
  nav button { padding: 10px 12px; border-radius: 10px; }
  nav button:hover { background: var(--surface); }
  nav button.active { background: var(--key-soft); color: var(--key); font-weight: 600; }
  .main { flex: 1; display: flex; flex-direction: column; min-width: 0; position: relative; overflow: hidden; }
  main, .task { position: relative; }
  .motion-bg { position: absolute; top: 0; left: 0; width: 1500px; height: 940px; background: url(/bg.png) 0 0 / 100% 100%; opacity: .55; animation: drift 4s ease-in-out infinite alternate; }
  @keyframes drift { from { transform: translateX(-80px); } to { transform: translateX(0); } }
  .motion .hero { background: rgba(30, 34, 28, .72); }
  .motion .card:not(.add) { animation: pulse 1.2s ease-in-out infinite alternate; }
  @keyframes pulse { from { opacity: 1; } to { opacity: .6; } }
  main { flex: 1; padding: 28px; display: flex; flex-direction: column; gap: 22px; overflow: auto; }
  .hero { height: 220px; box-sizing: border-box; background: var(--surface); border-radius: 24px; padding: 28px; display: flex; flex-direction: column; }
  .hero-text { flex: 1; display: flex; flex-direction: column; gap: 8px; }
  h1 { margin: 0; font-size: 34px; line-height: 1.1; }
  h2 { margin: 0; font-size: 13px; color: var(--muted); font-weight: 600; }
  h3 { margin: 8px 0 0; font-size: 20px; }
  .chips { display: flex; gap: 8px; }
  .chip { align-self: flex-start; padding: 4px 10px; border-radius: 99px; background: var(--surface-2); color: var(--muted); font-size: 12.5px; }
  .chip.key { background: var(--key-soft); color: var(--key); }
  .hero-action { display: flex; justify-content: flex-end; }
  .play { background: var(--key); color: var(--on-key); padding: 14px 34px; border-radius: 14px; font-size: 17px; font-weight: 700; }
  .play:hover { background: #a0cf80; }
  .cards { display: flex; gap: 14px; }
  .card { flex: 1; height: 150px; box-sizing: border-box; background: var(--surface); border-radius: 18px; padding: 20px; display: flex; flex-direction: column; gap: 6px; }
  .card:hover { background: var(--surface-2); }
  .card.add { background: var(--bg); border: 2px solid var(--surface-2); align-items: center; justify-content: center; color: var(--muted); }
  .card.add:hover { background: var(--surface); }
  .muted { color: var(--muted); }
  .small { font-size: 12.5px; }
  p { margin: 0; }
  .task { height: 56px; background: var(--sidebar); padding: 0 28px; display: flex; align-items: center; gap: 16px; }
  .bar { flex: 1; height: 6px; border-radius: 3px; background: var(--surface-2); overflow: hidden; }
  .fill { height: 100%; background: var(--key); border-radius: 3px; }
  .status { width: 260px; }
</style>
