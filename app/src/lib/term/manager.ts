export interface TerminalFrame {
  kind: 'output' | 'snapshot';
  seq: number;
  bytes: Uint8Array;
}

export function decodeFrame(message: ArrayBuffer | number[]): TerminalFrame | undefined {
  const bytes = Array.isArray(message) ? Uint8Array.from(message) : new Uint8Array(message);
  if (bytes.length < 9 || (bytes[0] !== 0x10 && bytes[0] !== 0x13)) return;
  const seq = Number(new DataView(bytes.buffer, bytes.byteOffset, bytes.length).getBigUint64(1, true));
  if (!Number.isSafeInteger(seq)) return;
  return { kind: bytes[0] === 0x10 ? 'output' : 'snapshot', seq, bytes: bytes.subarray(9) };
}

interface DeliveryOptions {
  schedule(run: () => void): void;
  write(data: Uint8Array, done: () => void, kind: TerminalFrame['kind']): void;
  reset(): void;
  ack(seq: number): void;
}

const RENDER_BATCH_BYTES = 256 * 1024;

/** Keeps output ordered across rendering callbacks and sends cumulative ACKs. */
export class TerminalDelivery {
  private frames: TerminalFrame[] = [];
  private busy = false;
  private disposed = false;
  private snapshotSeq: number | undefined;

  constructor(private readonly options: DeliveryOptions) {}

  push(frame: TerminalFrame) {
    if (this.disposed) return;
    this.frames.push(frame);
    this.schedule();
  }

  dispose() {
    this.disposed = true;
    this.frames = [];
  }

  private schedule() {
    if (this.disposed || this.busy || this.frames.length === 0) return;
    this.busy = true;
    this.options.schedule(() => this.flush());
  }

  private flush() {
    const first = this.frames[0];
    if (this.disposed || !first) return;

    let consumed = 1;
    let length = first.bytes.length;
    let ack = first.seq + length;
    while (consumed < this.frames.length && length < RENDER_BATCH_BYTES) {
      const next = this.frames[consumed];
      const continuous =
        next.kind === first.kind && next.seq === (first.kind === 'snapshot' ? first.seq : ack);
      if (!continuous) break;
      length += next.bytes.length;
      ack += next.bytes.length;
      consumed++;
    }
    const batch = this.frames.splice(0, consumed);
    const bytes = new Uint8Array(length);
    let offset = 0;
    for (const frame of batch) {
      bytes.set(frame.bytes, offset);
      offset += frame.bytes.length;
    }

    if (first.kind === 'snapshot') {
      if (this.snapshotSeq !== first.seq) this.options.reset();
      this.snapshotSeq = first.seq;
    } else {
      this.snapshotSeq = undefined;
    }
    this.options.write(bytes, () => {
      if (this.disposed) return;
      if (first.kind === 'output') this.options.ack(ack);
      this.busy = false;
      this.schedule();
    }, first.kind);
  }
}
