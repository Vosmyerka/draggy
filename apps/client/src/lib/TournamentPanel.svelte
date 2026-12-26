<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { formatMs, type DriverInfo, type HudSnapshot } from './types';
  import { tr, type Lang } from './i18n';

  let {
    hud,
    lang = 'ru',
    onStatus,
    onError,
  }: {
    hud: HudSnapshot;
    lang: Lang;
    onStatus: (msg: string) => void;
    onError: (msg: string) => void;
  } = $props();

  type Mode = 'bracket' | 'championship';
  let mode = $state<Mode>('bracket');

  // ==================== DRAG ELIMINATION BRACKET ====================
  interface BracketSlot {
    driverId: string | null;
    name: string;
  }
  interface BracketMatch {
    id: string;
    round: number;
    idx: number;
    a: BracketSlot | null;
    b: BracketSlot | null;
    winner: BracketSlot | null;
  }

  let bracketSize = $state<4 | 8 | 16>(4);
  let rounds = $state<BracketMatch[][]>([]);
  let activeMatchId = $state<string | null>(null);

  const racers = $derived(
    (hud.drivers ?? []).filter((d: DriverInfo) => (d.role ?? (d.spectator ? 'spectator' : 'racer')) === 'racer'),
  );
  const champion = $derived(
    rounds.length > 0 ? rounds[rounds.length - 1][0]?.winner ?? null : null,
  );

  function generateBracket() {
    const size = bracketSize;
    const shuffled = [...racers].sort(() => Math.random() - 0.5);
    const slots: BracketSlot[] = [];
    for (let i = 0; i < size; i++) {
      const r = shuffled[i];
      slots.push(r ? { driverId: r.driver_id, name: r.name } : { driverId: null, name: 'BYE' });
    }
    const totalRounds = Math.log2(size);
    const built: BracketMatch[][] = [];
    for (let r = 0; r < totalRounds; r++) {
      const matchCount = size / Math.pow(2, r + 1);
      const list: BracketMatch[] = [];
      for (let m = 0; m < matchCount; m++) {
        const a = r === 0 ? slots[m * 2] : null;
        const b = r === 0 ? slots[m * 2 + 1] : null;
        let winner: BracketSlot | null = null;
        if (r === 0 && a?.driverId && !b?.driverId) winner = a;
        if (r === 0 && !a?.driverId && b?.driverId) winner = b;
        list.push({ id: `r${r}-m${m}`, round: r, idx: m, a, b, winner });
      }
      built.push(list);
    }
    // Propagate any BYE winners into round 1
    for (const m of built[0]) {
      if (m.winner && built.length > 1) {
        const nextMatch = built[1][Math.floor(m.idx / 2)];
        if (m.idx % 2 === 0) nextMatch.a = m.winner;
        else nextMatch.b = m.winner;
      }
    }
    rounds = built;
    activeMatchId = null;
    onStatus(tr(lang, `Сетка на ${size} участников сформирована`, `Generated ${size}-slot elimination bracket`));
  }

  async function loadMatchIntoHeat(match: BracketMatch) {
    const ids = [match.a?.driverId, match.b?.driverId].filter((x): x is string => Boolean(x));
    if (ids.length === 0) {
      onError(tr(lang, 'В этой паре нет участников', 'No racers in this match'));
      return;
    }
    try {
      await invoke('judge_set_selected_drivers', { driverIds: ids });
      activeMatchId = match.id;
      onStatus(
        tr(
          lang,
          `Пара загружена в заезд: ${match.a?.name ?? '?'} vs ${match.b?.name ?? '?'}`,
          `Loaded match into heat: ${match.a?.name ?? '?'} vs ${match.b?.name ?? '?'}`,
        ),
      );
    } catch (e) {
      onError(String(e));
    }
  }

  function advanceWinner(roundIdx: number, matchIdx: number, slot: BracketSlot) {
    const nextRounds = rounds.map((r) => r.map((m) => ({ ...m })));
    nextRounds[roundIdx][matchIdx].winner = slot;
    if (roundIdx + 1 < nextRounds.length) {
      const nextMatch = nextRounds[roundIdx + 1][Math.floor(matchIdx / 2)];
      if (matchIdx % 2 === 0) nextMatch.a = slot;
      else nextMatch.b = slot;
    }
    rounds = nextRounds;
    onStatus(tr(lang, `Победитель пары: ${slot.name}`, `Match winner: ${slot.name}`));
  }

  function autoDetectMatchWinner() {
    if (!activeMatchId || (hud.final_results?.length ?? 0) === 0) return;
    for (let r = 0; r < rounds.length; r++) {
      for (let m = 0; m < rounds[r].length; m++) {
        const match = rounds[r][m];
        if (match.id !== activeMatchId) continue;
        const winnerEntry = hud.final_results.find(
          (e) => e.valid && (e.driver_id === match.a?.driverId || e.driver_id === match.b?.driverId),
        );
        if (winnerEntry) {
          const slot = winnerEntry.driver_id === match.a?.driverId ? match.a! : match.b!;
          advanceWinner(r, m, slot);
          return;
        }
      }
    }
    onError(tr(lang, 'Нет валидного финиша для активной пары', 'No valid finish found for active match'));
  }

  // ==================== CIRCUIT CHAMPIONSHIP POINTS ====================
  const F1_POINTS = [25, 18, 15, 12, 10, 8, 6, 4, 2, 1];
  interface ChampRound {
    id: number;
    trackName: string;
    results: Array<{ name: string; points: number; position: number; fastestLap: boolean; timeMs: number | null }>;
  }
  let champRounds = $state<ChampRound[]>([]);

  const champStandings = $derived.by(() => {
    const map = new Map<string, { name: string; points: number; wins: number; podiums: number; fastestLaps: number; races: number }>();
    for (const r of champRounds) {
      for (const e of r.results) {
        const cur = map.get(e.name) ?? { name: e.name, points: 0, wins: 0, podiums: 0, fastestLaps: 0, races: 0 };
        cur.points += e.points;
        cur.races += 1;
        if (e.position === 1) cur.wins += 1;
        if (e.position <= 3) cur.podiums += 1;
        if (e.fastestLap) cur.fastestLaps += 1;
        map.set(e.name, cur);
      }
    }
    return Array.from(map.values()).sort((a, b) => b.points - a.points || b.wins - a.wins);
  });

  function recordCurrentRaceToChampionship() {
    const fins = hud.final_results ?? [];
    if (fins.length === 0) {
      onError(tr(lang, 'Нет завершённых результатов заезда для зачёта', 'No finished race results to record'));
      return;
    }
    let fastestDriverId: string | null = null;
    let fastestMs = Infinity;
    for (const f of fins) {
      if (f.valid && f.best_lap_ms != null && f.best_lap_ms < fastestMs) {
        fastestMs = f.best_lap_ms;
        fastestDriverId = f.driver_id;
      }
    }
    let validRank = 0;
    const scored = fins.map((f) => {
      const isClassified = f.status === 'finished' && f.valid;
      const basePts = isClassified ? (F1_POINTS[validRank++] ?? 0) : 0;
      const fl = fastestDriverId === f.driver_id && basePts > 0;
      return {
        name: f.name,
        position: f.position,
        points: basePts + (fl ? 1 : 0),
        fastestLap: fl,
        timeMs: f.total_ms ?? null,
      };
    });
    champRounds = [
      ...champRounds,
      { id: champRounds.length + 1, trackName: hud.track_name ?? 'Race', results: scored },
    ];
    onStatus(tr(lang, `Этап #${champRounds.length} зачтён в чемпионат!`, `Round #${champRounds.length} added to championship!`));
  }

  async function copyChampionshipText() {
    const lines = [
      `🏆 DRAGGY Championship (${champRounds.length} ${tr(lang, 'этап.', 'rounds')})`,
      ...champStandings.map(
        (s, i) => `${i + 1}. ${s.name} — ${s.points} pts (W:${s.wins}, P:${s.podiums}, FL:${s.fastestLaps})`,
      ),
    ];
    try {
      await navigator.clipboard.writeText(lines.join('\n'));
      onStatus(tr(lang, 'Таблица чемпионата скопирована для Discord!', 'Championship standings copied for Discord!'));
    } catch (e) {
      onError(String(e));
    }
  }
</script>

<div class="space-y-4 text-xs">
  <!-- Mode Switcher -->
  <div class="flex flex-wrap items-center gap-2">
    <button
      onclick={() => (mode = 'bracket')}
      class="px-3.5 py-2 rounded-xl font-bold cursor-pointer {mode === 'bracket'
        ? 'bg-amber-500 text-zinc-950'
        : 'bg-zinc-900 border border-zinc-800 text-zinc-300 hover:text-white'}"
    >
      🔥 {tr(lang, 'Драг-сетка (на выбывание)', 'Drag Elimination Bracket')}
    </button>
    <button
      onclick={() => (mode = 'championship')}
      class="px-3.5 py-2 rounded-xl font-bold cursor-pointer {mode === 'championship'
        ? 'bg-amber-500 text-zinc-950'
        : 'bg-zinc-900 border border-zinc-800 text-zinc-300 hover:text-white'}"
    >
      🏆 {tr(lang, 'Чемпионат (очки по этапам)', 'Championship Points')} ({champRounds.length})
    </button>
  </div>

  {#if mode === 'bracket'}
    <div class="p-4 rounded-2xl bg-zinc-900/75 border border-zinc-800 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-zinc-400">{tr(lang, 'Размер сетки:', 'Bracket size:')}</span>
          {#each [4, 8, 16] as sz}
            <button
              onclick={() => (bracketSize = sz as 4 | 8 | 16)}
              class="px-2.5 py-1 rounded-lg font-bold cursor-pointer {bracketSize === sz
                ? 'bg-amber-500 text-zinc-950'
                : 'bg-zinc-950 border border-zinc-800 text-zinc-400'}"
            >
              {sz}
            </button>
          {/each}
          <button
            onclick={generateBracket}
            class="px-3.5 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-black cursor-pointer"
          >
            🎲 {tr(lang, 'Сформировать сетку', 'Generate Bracket')} ({racers.length})
          </button>
        </div>
        {#if activeMatchId && (hud.final_results?.length ?? 0) > 0}
          <button
            onclick={autoDetectMatchWinner}
            class="px-3 py-1.5 rounded-xl bg-purple-500 hover:bg-purple-400 text-zinc-950 font-bold cursor-pointer"
          >
            ⚡ {tr(lang, 'Зачесть победителя из финиша', 'Auto-Advance Winner')}
          </button>
        {/if}
      </div>

      {#if champion}
        <div class="p-3.5 rounded-xl bg-amber-500/20 border-2 border-amber-400 text-center">
          <div class="text-base font-black text-amber-300">
            🏆 {tr(lang, 'ЧЕМПИОН ТУРНИРА:', 'TOURNAMENT CHAMPION:')} {champion.name}
          </div>
        </div>
      {/if}

      {#if rounds.length === 0}
        <p class="text-zinc-500">
          {tr(lang, 'Нажмите «Сформировать сетку» — участники комнаты автоматически распределятся по парам. Судья сможет загружать любую пару в текущий заезд в 1 клик.', 'Click "Generate Bracket" to seed room racers into pairs. The Judge can load any pair into the live heat in 1 click.')}
        </p>
      {:else}
        <div class="flex gap-4 overflow-x-auto pb-2">
          {#each rounds as rMatches, rIdx}
            <div class="min-w-52 space-y-2.5">
              <div class="text-[11px] font-black uppercase text-amber-400">
                {rIdx === rounds.length - 1
                  ? tr(lang, 'Финал', 'Final')
                  : rIdx === rounds.length - 2
                    ? tr(lang, 'Полуфинал', 'Semifinals')
                    : `${tr(lang, 'Раунд', 'Round')} ${rIdx + 1}`}
              </div>
              {#each rMatches as match, mIdx}
                <div class="p-2.5 rounded-xl bg-zinc-950 border space-y-1.5 {activeMatchId === match.id ? 'border-purple-400 shadow-lg shadow-purple-500/15' : 'border-zinc-800'}">
                  <div class="flex items-center justify-between gap-1">
                    <span class="truncate font-semibold {match.winner?.name === match.a?.name && match.a?.driverId ? 'text-emerald-400 font-black' : 'text-zinc-200'}">
                      {match.a?.name ?? '—'}
                    </span>
                    {#if match.a?.driverId && !match.winner}
                      <button
                        onclick={() => advanceWinner(rIdx, mIdx, match.a!)}
                        class="px-1.5 py-0.5 rounded bg-zinc-800 hover:bg-emerald-500 hover:text-zinc-950 text-[10px] font-bold cursor-pointer"
                      >
                        WIN
                      </button>
                    {/if}
                  </div>
                  <div class="border-t border-zinc-800/80"></div>
                  <div class="flex items-center justify-between gap-1">
                    <span class="truncate font-semibold {match.winner?.name === match.b?.name && match.b?.driverId ? 'text-emerald-400 font-black' : 'text-zinc-200'}">
                      {match.b?.name ?? '—'}
                    </span>
                    {#if match.b?.driverId && !match.winner}
                      <button
                        onclick={() => advanceWinner(rIdx, mIdx, match.b!)}
                        class="px-1.5 py-0.5 rounded bg-zinc-800 hover:bg-emerald-500 hover:text-zinc-950 text-[10px] font-bold cursor-pointer"
                      >
                        WIN
                      </button>
                    {/if}
                  </div>
                  {#if match.a?.driverId && match.b?.driverId && !match.winner}
                    <button
                      onclick={() => loadMatchIntoHeat(match)}
                      class="w-full mt-1 py-1 rounded-lg bg-purple-500/20 hover:bg-purple-500/35 border border-purple-500/40 text-purple-200 font-bold text-[10px] cursor-pointer"
                    >
                      🚦 {tr(lang, 'Загрузить пару в заезд', 'Load Pair into Heat')}
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <!-- Championship Points Table -->
    <div class="p-4 rounded-2xl bg-zinc-900/75 border border-zinc-800 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="font-bold text-sm text-amber-400">
            🏆 {tr(lang, 'Таблица очков чемпионата (25-18-15-12-10-8-6-4-2-1 + 1 FL)', 'Championship Standings (25-18-15-12-10-8-6-4-2-1 + 1 FL)')}
          </div>
          <div class="text-[11px] text-zinc-400">
            {tr(lang, 'После каждого финиша нажмите «Зачесть этап» — очки суммируются автоматически.', 'Click "Record Round" after each race finish to accumulate championship points.')}
          </div>
        </div>
        <div class="flex gap-1.5">
          <button
            onclick={recordCurrentRaceToChampionship}
            disabled={(hud.final_results?.length ?? 0) === 0}
            class="px-3 py-1.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-black cursor-pointer disabled:opacity-40"
          >
            ➕ {tr(lang, 'Зачесть текущий заезд', 'Record Current Race')}
          </button>
          {#if champStandings.length > 0}
            <button
              onclick={copyChampionshipText}
              class="px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
            >
              📋 Discord
            </button>
            <button
              onclick={() => (champRounds = [])}
              class="px-2.5 py-1.5 rounded-xl bg-red-500/15 text-red-300 hover:bg-red-500 hover:text-white cursor-pointer"
            >
              🗑
            </button>
          {/if}
        </div>
      </div>

      {#if champStandings.length === 0}
        <p class="text-zinc-500">{tr(lang, 'Зачтённых этапов пока нет.', 'No rounds recorded yet.')}</p>
      {:else}
        <table class="w-full tabular-nums">
          <thead class="text-zinc-500 border-b border-zinc-800 text-left">
            <tr>
              <th class="py-1.5">#</th>
              <th>{tr(lang, 'Пилот', 'Driver')}</th>
              <th>{tr(lang, 'Этапы', 'Races')}</th>
              <th>{tr(lang, 'Победы', 'Wins')}</th>
              <th>{tr(lang, 'Подиумы', 'Podiums')}</th>
              <th>FL</th>
              <th class="text-right">{tr(lang, 'Очки', 'Points')}</th>
            </tr>
          </thead>
          <tbody>
            {#each champStandings as row, i}
              <tr class="border-b border-zinc-800/50">
                <td class="py-1.5 font-black {i === 0 ? 'text-amber-400' : 'text-zinc-400'}">P{i + 1}</td>
                <td class="font-bold text-zinc-100">{row.name}</td>
                <td class="text-zinc-400">{row.races}</td>
                <td class="text-emerald-400 font-bold">{row.wins}</td>
                <td class="text-sky-300">{row.podiums}</td>
                <td class="text-purple-300">{row.fastestLaps}</td>
                <td class="text-right font-mono text-sm font-black text-amber-300">{row.points}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}

      {#if champRounds.length > 0}
        <div class="pt-2 border-t border-zinc-800 space-y-1">
          <div class="text-[10px] font-bold uppercase text-zinc-500">{tr(lang, 'Зачтённые этапы', 'Recorded Rounds')}</div>
          {#each champRounds as r}
            <div class="text-[11px] text-zinc-400">
              <strong class="text-zinc-200">#{r.id} {r.trackName}:</strong>
              {r.results.slice(0, 3).map((e) => `P${e.position} ${e.name} (${formatMs(e.timeMs)}, +${e.points})`).join(' · ')}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>
