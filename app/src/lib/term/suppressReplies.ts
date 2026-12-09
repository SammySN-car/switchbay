export interface Disposable {
  dispose(): void;
}

export interface FunctionIdentifier {
  prefix?: string;
  intermediates?: string;
  final: string;
}

export interface TerminalWithParser {
  parser: {
    registerCsiHandler(
      id: FunctionIdentifier,
      callback: (params: (number | number[])[]) => boolean
    ): Disposable;
    registerDcsHandler(
      id: FunctionIdentifier,
      callback: (data: string, param: (number | number[])[]) => boolean
    ): Disposable;
    registerOscHandler(ident: number, callback: (data: string) => boolean): Disposable;
  };
}

/**
 * Registers xterm.js 6 parser handlers that swallow terminal query responses before they reach `onData`.
 *
 * Call once immediately after `new Terminal(...)` and before the first `write`.
 */
export function suppressReplies(term: TerminalWithParser): Disposable {
  const parser = term.parser;
  const swallow = (): boolean => true;

  const disposables: Disposable[] = [
    parser.registerCsiHandler({ final: 'c' }, swallow), // DA1
    parser.registerCsiHandler({ prefix: '>', final: 'c' }, swallow), // DA2
    parser.registerCsiHandler({ prefix: '=', final: 'c' }, swallow), // DA3
    parser.registerCsiHandler({ final: 'n' }, swallow), // DSR 5n, CPR 6n
    parser.registerCsiHandler({ prefix: '?', final: 'n' }, swallow), // DECXCPR, ?996n color scheme
    parser.registerCsiHandler({ intermediates: '$', final: 'p' }, swallow), // DECRQM ANSI
    parser.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, swallow), // DECRQM private
    parser.registerCsiHandler({ prefix: '>', final: 'q' }, swallow), // XTVERSION
    parser.registerCsiHandler({ prefix: '?', final: 'u' }, swallow), // kitty keyboard query
    parser.registerCsiHandler(
      { final: 't' },
      (ps) =>
        typeof ps[0] === 'number' && [11, 13, 14, 15, 16, 18, 19, 20, 21].includes(ps[0])
    ), // window reports; 22/23 title stack still run
    parser.registerCsiHandler(
      { prefix: '?', final: 'h' },
      (ps) => ps.length === 1 && ps[0] === 2031
    ), // block DECSET 2031 unsolicited ?997n
    parser.registerDcsHandler({ intermediates: '$', final: 'q' }, swallow), // DECRQSS
    parser.registerDcsHandler({ intermediates: '+', final: 'q' }, swallow), // XTGETTCAP
    ...[4, 10, 11, 12, 17, 19].map((id) =>
      parser.registerOscHandler(id, (d) => d.split(';').includes('?'))
    ),
    parser.registerOscHandler(52, (d) => d.split(';')[1] === '?'),
  ];

  return {
    dispose: () => {
      for (const d of disposables) {
        d.dispose();
      }
    },
  };
}
