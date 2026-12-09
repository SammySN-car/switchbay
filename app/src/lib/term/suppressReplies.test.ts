import { describe, expect, it } from 'vitest';
import pkg from '@xterm/headless';
const { Terminal } = pkg;
import { suppressReplies } from './suppressReplies';

const ESC = '\x1b';
const ST = '\x1b\\';
const BEL = '\x07';

interface InternalTerminalCore {
  _core: {
    _inputHandler: {
      onColor?: (cb: (events: Array<{ type: number }>) => void) => void;
      onRequestColorSchemeQuery?: (cb: () => void) => void;
      onRequestWindowsOptionsReport?: (cb: () => void) => void;
    };
    coreService: {
      decPrivateModes: {
        colorSchemeUpdates: boolean;
      };
    };
  };
}

function writeAsync(term: InstanceType<typeof Terminal>, data: string): Promise<void> {
  return new Promise((resolve) => term.write(data, resolve));
}

type ExtendedOptions = NonNullable<ConstructorParameters<typeof Terminal>[0]> & {
  vtExtensions?: { kittyKeyboard: boolean };
};

function createHarness(): {
  term: InstanceType<typeof Terminal>;
  emitted: string[];
  colorReports: number[];
  titleEvents: string[];
  colorSets: unknown[];
} {
  const options: ExtendedOptions = {
    cols: 80,
    rows: 24,
    allowProposedApi: true,
    vtExtensions: { kittyKeyboard: true },
    windowOptions: {
      getWinSizePixels: true,
      getCellSizePixels: true,
      getWinSizeChars: true,
      getScreenSizeChars: true,
      pushTitle: true,
      popTitle: true,
    },
  };
  const term = new Terminal(options);
  const emitted: string[] = [];
  const colorReports: number[] = [];
  const titleEvents: string[] = [];
  const colorSets: unknown[] = [];

  term.onData((chunk) => emitted.push(chunk));
  term.onTitleChange((title) => titleEvents.push(title));

  const internal = term as unknown as InternalTerminalCore;
  internal._core._inputHandler.onColor?.((events) => {
    for (const ev of events) {
      if (ev.type === 0) {
        colorReports.push(ev.type);
      } else {
        colorSets.push(ev);
      }
    }
  });
  internal._core._inputHandler.onRequestColorSchemeQuery?.(() => {
    emitted.push('<colorSchemeQuery>');
  });
  internal._core._inputHandler.onRequestWindowsOptionsReport?.(() => {
    emitted.push('<windowsOptionsReport>');
  });

  return { term, emitted, colorReports, titleEvents, colorSets };
}

describe('VT-07 suppressReplies (@xterm/headless)', () => {
  const queryMatrix: Array<[string, string]> = [
    ['DA1 CSI c', `${ESC}[c`],
    ['DA1 CSI 0 c', `${ESC}[0c`],
    ['DA2 CSI > c', `${ESC}[>c`],
    ['DA3 CSI = c', `${ESC}[=c`],
    ['DSR CSI 5 n', `${ESC}[5n`],
    ['CPR CSI 6 n', `${ESC}[6n`],
    ['DECXCPR CSI ? 6 n', `${ESC}[?6n`],
    ['colour scheme CSI ? 996 n', `${ESC}[?996n`],
    ['DECRQM CSI ? 2004 $ p', `${ESC}[?2004$p`],
    ['DECRQM ANSI CSI 4 $ p', `${ESC}[4$p`],
    ['XTVERSION CSI > q', `${ESC}[>q`],
    ['XTVERSION CSI > 0 q', `${ESC}[>0q`],
    ['CSI 14 t', `${ESC}[14t`],
    ['CSI 16 t', `${ESC}[16t`],
    ['CSI 18 t', `${ESC}[18t`],
    ['kitty CSI ? u', `${ESC}[?u`],
    ['DECRQSS DCS $ q m', `${ESC}P$qm${ST}`],
    ['XTGETTCAP DCS + q', `${ESC}P+q544e${ST}`],
    ['OSC 4;1;?', `${ESC}]4;1;?${ST}`],
    ['OSC 10;?', `${ESC}]10;?${ST}`],
    ['OSC 11;? BEL', `${ESC}]11;?${BEL}`],
    ['OSC 12;?', `${ESC}]12;?${ST}`],
    ['OSC 7501;?', `${ESC}]7501;?${ST}`],
    ['ESC Z (DECID)', `${ESC}Z`],
    ['ENQ 0x05', '\x05'],
    ['DECSET 2031', `${ESC}[?2031h`],
  ];

  it('produces zero onData or query-report emissions across every query row', async () => {
    // Baseline without suppressReplies MUST emit replies and enable 2031 so suppression is proven active.
    const baseline = createHarness();
    await writeAsync(baseline.term, `${ESC}[c${ESC}[?2031h`);
    expect(baseline.emitted.length).toBeGreaterThan(0);
    baseline.term.dispose();

    for (const [label, seq] of queryMatrix) {
      const { term, emitted, colorReports } = createHarness();
      const disposable = suppressReplies(term);
      await writeAsync(term, seq);
      const internal = term as unknown as InternalTerminalCore;
      expect(
        Boolean(internal._core.coreService.decPrivateModes.colorSchemeUpdates),
        `${label} should not enable colorSchemeUpdates`
      ).toBe(false);
      expect(emitted, `${label} must emit no onData`).toEqual([]);
      expect(colorReports, `${label} must emit no onColor REPORT`).toEqual([]);
      disposable.dispose();
      term.dispose();
    }
  });

  it('preserves OSC 10 color sets, titles, title stack, alt screen, and bracketed paste', async () => {
    const { term, emitted, titleEvents, colorSets } = createHarness();
    const disposable = suppressReplies(term);

    await writeAsync(term, `${ESC}]10;#ff0000${ST}`);
    expect(colorSets.length).toBeGreaterThan(0);

    await writeAsync(term, `${ESC}]2;hello${ST}`);
    expect(titleEvents.at(-1)).toBe('hello');

    await writeAsync(
      term,
      `${ESC}]2;a${ST}${ESC}[22;0t${ESC}]2;x${ST}${ESC}[23;0t`
    );
    expect(titleEvents.at(-1)).toBe('a');

    await writeAsync(term, `${ESC}[?1049h`);
    expect(term.buffer.active.type).toBe('alternate');

    await writeAsync(term, `${ESC}[?2004h`);
    expect(term.modes.bracketedPasteMode).toBe(true);

    expect(emitted).toEqual([]);
    disposable.dispose();
    term.dispose();
  });
});
