// S-23 / U-25: can xterm.js 6 replies be fully suppressed with parser handlers?
// Bundled from xterm.js source (src/headless/public/Terminal.ts) with an already-present esbuild; see run.ps1.
// Prints a table: for each query, what onData emitted (and onColor REPORT events, which the browser build
// turns into OSC 4/10/11/12 replies in CoreBrowserTerminal._handleColorEvent) under three configurations:
//   baseline  : no handlers
//   spec      : exactly the handlers from docs/03-ipc-protocol.md §8.5
//   final     : the recommended suppressReplies() below
import { Terminal } from 'xterm-src/headless/public/Terminal';

type T = any;
const ESC = '\x1b', ST = '\x1b\\', BEL = '\x07';

function specHandlers(term: T): void {
  term.parser.registerCsiHandler({ final: 'c' }, () => true);
  term.parser.registerCsiHandler({ prefix: '>', final: 'c' }, () => true);
  term.parser.registerCsiHandler({ prefix: '=', final: 'c' }, () => true);
  term.parser.registerCsiHandler({ final: 'n' }, () => true);
  term.parser.registerCsiHandler({ prefix: '?', final: 'n' }, () => true);
  term.parser.registerCsiHandler({ intermediates: '$', final: 'p' }, () => true);
  term.parser.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, () => true);
  term.parser.registerCsiHandler({ prefix: '>', final: 'q' }, () => true);
  term.parser.registerCsiHandler({ final: 't' }, (p: any[]) => p[0] === 14 || p[0] === 16 || p[0] === 18 || p[0] === 19 ? true : false);
  for (const id of [4, 10, 11, 12, 7501]) term.parser.registerOscHandler(id, (d: string) => d.includes('?'));
}

// Recommended (normative candidate for app/src/lib/term/suppressReplies.ts).
export function suppressReplies(term: T): { dispose(): void } {
  const p = term.parser;
  const swallow = () => true;
  const ds = [
    p.registerCsiHandler({ final: 'c' }, swallow),                                   // DA1  CSI c / CSI 0 c
    p.registerCsiHandler({ prefix: '>', final: 'c' }, swallow),                      // DA2
    p.registerCsiHandler({ prefix: '=', final: 'c' }, swallow),                      // DA3 (xterm.js has no default; harmless)
    p.registerCsiHandler({ final: 'n' }, swallow),                                   // DSR 5n, CPR 6n
    p.registerCsiHandler({ prefix: '?', final: 'n' }, swallow),                      // DECXCPR ?6n, ?996n colour-scheme query
    p.registerCsiHandler({ intermediates: '$', final: 'p' }, swallow),               // DECRQM ANSI
    p.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, swallow),  // DECRQM private
    p.registerCsiHandler({ prefix: '>', final: 'q' }, swallow),                      // XTVERSION
    p.registerCsiHandler({ prefix: '?', final: 'u' }, swallow),                      // kitty keyboard query (only replies if vtExtensions.kittyKeyboard)
    p.registerCsiHandler({ final: 't' }, (ps: any[]) => [11, 13, 14, 15, 16, 18, 19, 20, 21].includes(ps[0] as number)), // window-op reports; 22/23 title stack still run
    p.registerCsiHandler({ prefix: '?', final: 'h' }, (ps: any[]) => ps.length === 1 && ps[0] === 2031), // DECSET 2031 => unsolicited ?997;Nn on theme change
    p.registerDcsHandler({ intermediates: '$', final: 'q' }, swallow),               // DECRQSS -> DCS 1/0 $ r ... ST
    p.registerDcsHandler({ intermediates: '+', final: 'q' }, swallow),               // XTGETTCAP (no default today; future-proof)
    ...[4, 10, 11, 12, 17, 19].map((id) => p.registerOscHandler(id, (d: string) => d.split(';').includes('?'))), // colour queries; sets fall through
    p.registerOscHandler(52, (d: string) => d.split(';')[1] === '?'),                // clipboard read (only if a clipboard addon is loaded)
  ];
  return { dispose: () => ds.forEach((d: any) => d.dispose()) };
}

const queries: [string, string][] = [
  ['DA1 CSI c', ESC + '[c'], ['DA1 CSI 0 c', ESC + '[0c'], ['DA2 CSI > c', ESC + '[>c'], ['DA3 CSI = c', ESC + '[=c'],
  ['DSR CSI 5 n', ESC + '[5n'], ['CPR CSI 6 n', ESC + '[6n'], ['DECXCPR CSI ? 6 n', ESC + '[?6n'], ['colour scheme CSI ? 996 n', ESC + '[?996n'],
  ['DECRQM CSI ? 2004 $ p', ESC + '[?2004$p'], ['DECRQM ANSI CSI 4 $ p', ESC + '[4$p'], ['XTVERSION CSI > q', ESC + '[>q'], ['XTVERSION CSI > 0 q', ESC + '[>0q'],
  ['CSI 14 t', ESC + '[14t'], ['CSI 16 t', ESC + '[16t'], ['CSI 18 t', ESC + '[18t'], ['kitty CSI ? u', ESC + '[?u'],
  ['DECRQSS DCS $ q m', ESC + 'P$qm' + ST], ['XTGETTCAP DCS + q', ESC + 'P+q544e' + ST],
  ['OSC 4;1;?', ESC + ']4;1;?' + ST], ['OSC 10;?', ESC + ']10;?' + ST], ['OSC 11;? BEL', ESC + ']11;?' + BEL], ['OSC 12;?', ESC + ']12;?' + ST],
  ['OSC 7501;?', ESC + ']7501;?' + ST], ['ESC Z (DECID)', ESC + 'Z'], ['ENQ 0x05', '\x05'],
  ['DECSET 2031 then theme change', ESC + '[?2031h'],
];
// Sequences that must still take effect with suppression on.
const effects: [string, string, (t: T) => string][] = [
  ['OSC 10 set still applies', ESC + ']10;#ff0000' + ST, (t) => 'colorEvents=' + JSON.stringify(t.__colors.splice(0))],
  ['OSC 2 title still applies', ESC + ']2;hello' + ST, (t) => 'title=' + t.__title],
  ['CSI 22;0 t / 23;0 t title stack (expect a)', ESC + ']2;a' + ST + ESC + '[22;0t' + ESC + ']2;x' + ST + ESC + '[23;0t', (t) => 'title=' + t.__title],
  ['CSI ? 1049 h alt screen still applies', ESC + '[?1049h', (t) => 'buffer=' + t.buffer.active.type],
  ['CSI ? 2004 h bracketed paste still applies', ESC + '[?2004h', (t) => 'bracketedPaste=' + t.modes.bracketedPasteMode],
];

function mk(): T {
  const t: T = new Terminal({ cols: 80, rows: 24, allowProposedApi: true, vtExtensions: { kittyKeyboard: true } as any,
    windowOptions: { getWinSizePixels: true, getCellSizePixels: true, getWinSizeChars: true, getScreenSizeChars: true, pushTitle: true, popTitle: true } as any });
  t.__data = [] as string[]; t.__colors = [] as any[]; t.__title = '';
  t.onData((d: string) => t.__data.push(d));
  t.onTitleChange((s: string) => { t.__title = s; });
  t._core._inputHandler.onColor((ev: any[]) => { for (const r of ev) t.__colors.push(r); });
  t._core._inputHandler.onRequestColorSchemeQuery(() => t.__data.push('<colorSchemeQuery event: browser replies CSI ?997;Nn>'));
  t._core._inputHandler.onRequestWindowsOptionsReport((k: any) => t.__data.push('<windowsOptionsReport event ' + k + ': browser replies CSI 4/6;h;w t>'));
  return t;
}
const write = (t: T, s: string) => new Promise<void>((r) => t.write(s, r));
const vis = (s: string) => s.replace(/\x1b/g, '\\e').replace(/\x07/g, '\\a').replace(/[\x00-\x1f]/g, (c) => '\\x' + c.charCodeAt(0).toString(16).padStart(2, '0'));

async function main() {
  const configs: [string, (t: T) => void][] = [['baseline', () => {}], ['spec', specHandlers], ['final', (t) => { suppressReplies(t); }]];
  const rows: any[] = [];
  for (const [q, seq] of queries) {
    const row: any = { query: q };
    for (const [name, setup] of configs) {
      const t = mk(); setup(t);
      await write(t, seq);
      if (q.startsWith('DECSET 2031')) { t._core.coreService.decPrivateModes.colorSchemeUpdates && t.__data.push('<mode 2031 ON: browser would emit CSI ?997;Nn on every theme change>'); }
      const reports = t.__colors.filter((c: any) => c.type === 0 /* ColorRequestType.REPORT */);
      row[name] = vis(t.__data.join(' ')) + (reports.length ? ' <onColor REPORT x' + reports.length + ': browser replies OSC>' : '') || '-';
      t.dispose();
    }
    rows.push(row);
  }
  console.log('### replies (onData) per configuration');
  for (const r of rows) console.log(JSON.stringify(r));
  console.log('### side effects that must survive suppressReplies()');
  for (const [n, seq, check] of effects) {
    const t = mk(); suppressReplies(t); await write(t, seq); console.log(JSON.stringify({ check: n, result: check(t), onData: vis(t.__data.join(' ')) || '-' })); t.dispose();
  }
}
main();
