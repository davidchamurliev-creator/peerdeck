export interface QrSvgData {
  size: number;
  path: string;
}

interface VersionSpec {
  version: number;
  ecPerBlock: number;
  groups: ReadonlyArray<readonly [number, number]>;
  alignment: readonly number[];
}

const VERSION_SPECS: readonly VersionSpec[] = [
  { version: 1, ecPerBlock: 7, groups: [[1, 19]], alignment: [] },
  { version: 2, ecPerBlock: 10, groups: [[1, 34]], alignment: [6, 18] },
  { version: 3, ecPerBlock: 15, groups: [[1, 55]], alignment: [6, 22] },
  { version: 4, ecPerBlock: 20, groups: [[1, 80]], alignment: [6, 26] },
  { version: 5, ecPerBlock: 26, groups: [[1, 108]], alignment: [6, 30] },
  { version: 6, ecPerBlock: 18, groups: [[2, 68]], alignment: [6, 34] },
  { version: 7, ecPerBlock: 20, groups: [[2, 78]], alignment: [6, 22, 38] },
  { version: 8, ecPerBlock: 24, groups: [[2, 97]], alignment: [6, 24, 42] },
  { version: 9, ecPerBlock: 30, groups: [[2, 116]], alignment: [6, 26, 46] },
  { version: 10, ecPerBlock: 18, groups: [[2, 68], [2, 69]], alignment: [6, 28, 50] }
];

const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);

(function initGaloisTables() {
  let x = 1;
  for (let i = 0; i < 255; i += 1) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) {
      x ^= 0x11d;
    }
  }
  for (let i = 255; i < 512; i += 1) {
    GF_EXP[i] = GF_EXP[i - 255];
  }
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) {
    return 0;
  }
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function buildRsGenerator(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i += 1) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i];
    for (let j = 0; j < poly.length; j += 1) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function computeRsEcc(data: Uint8Array, ecLen: number): Uint8Array {
  const gen = buildRsGenerator(ecLen);
  const rem = new Uint8Array(ecLen);
  for (let i = 0; i < data.length; i += 1) {
    const factor = data[i] ^ rem[0];
    for (let j = 0; j < ecLen - 1; j += 1) {
      rem[j] = rem[j + 1];
    }
    rem[ecLen - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecLen; j += 1) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function totalDataCodewords(spec: VersionSpec): number {
  let sum = 0;
  for (const [count, dataLen] of spec.groups) {
    sum += count * dataLen;
  }
  return sum;
}

function selectVersion(byteLength: number): VersionSpec | null {
  for (const spec of VERSION_SPECS) {
    const countBits = spec.version <= 9 ? 8 : 16;
    const capacityBits = totalDataCodewords(spec) * 8;
    const neededBits = 4 + countBits + byteLength * 8;
    if (neededBits <= capacityBits) {
      return spec;
    }
  }
  return null;
}

function encodeDataCodewords(bytes: Uint8Array, spec: VersionSpec): Uint8Array {
  const dataCap = totalDataCodewords(spec);
  const capBits = dataCap * 8;
  const bits: number[] = [];

  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i -= 1) {
      bits.push((val >>> i) & 1);
    }
  };

  pushBits(0b0100, 4);
  pushBits(bytes.length, spec.version <= 9 ? 8 : 16);
  for (let i = 0; i < bytes.length; i += 1) {
    pushBits(bytes[i], 8);
  }

  const terminator = Math.min(4, capBits - bits.length);
  for (let i = 0; i < terminator; i += 1) {
    bits.push(0);
  }
  while (bits.length % 8 !== 0) {
    bits.push(0);
  }

  const out = new Uint8Array(dataCap);
  let byteIdx = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let v = 0;
    for (let b = 0; b < 8; b += 1) {
      v = (v << 1) | bits[i + b];
    }
    out[byteIdx] = v;
    byteIdx += 1;
  }

  let padToggle = 0;
  while (byteIdx < dataCap) {
    out[byteIdx] = padToggle === 0 ? 0xec : 0x11;
    padToggle ^= 1;
    byteIdx += 1;
  }

  return out;
}

function interleaveCodewords(data: Uint8Array, spec: VersionSpec): Uint8Array {
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  let maxDataLen = 0;

  for (const [count, dataLen] of spec.groups) {
    maxDataLen = Math.max(maxDataLen, dataLen);
    for (let i = 0; i < count; i += 1) {
      const slice = data.subarray(offset, offset + dataLen);
      offset += dataLen;
      dataBlocks.push(slice);
      ecBlocks.push(computeRsEcc(slice, spec.ecPerBlock));
    }
  }

  const totalLen = data.length + dataBlocks.length * spec.ecPerBlock;
  const result = new Uint8Array(totalLen);
  let pos = 0;

  for (let i = 0; i < maxDataLen; i += 1) {
    for (let b = 0; b < dataBlocks.length; b += 1) {
      if (i < dataBlocks[b].length) {
        result[pos] = dataBlocks[b][i];
        pos += 1;
      }
    }
  }

  for (let i = 0; i < spec.ecPerBlock; i += 1) {
    for (let b = 0; b < ecBlocks.length; b += 1) {
      result[pos] = ecBlocks[b][i];
      pos += 1;
    }
  }

  return result;
}

function computeFormatBits(mask: number): number {
  const data = (0b01 << 3) | (mask & 0x7);
  let rem = data << 10;
  for (let i = 4; i >= 0; i -= 1) {
    if (rem & (1 << (i + 10))) {
      rem ^= 0x537 << i;
    }
  }
  return ((data << 10) | rem) ^ 0x5412;
}

function computeVersionBits(version: number): number {
  let rem = version << 12;
  for (let i = 5; i >= 0; i -= 1) {
    if (rem & (1 << (i + 12))) {
      rem ^= 0x1f25 << i;
    }
  }
  return (version << 12) | rem;
}

function createMatrix(size: number): Uint8Array[] {
  const rows: Uint8Array[] = [];
  for (let r = 0; r < size; r += 1) {
    rows.push(new Uint8Array(size));
  }
  return rows;
}

function setFunctionModule(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  r: number,
  c: number,
  dark: boolean
): void {
  modules[r][c] = dark ? 1 : 0;
  isFunc[r][c] = 1;
}

function drawFinderPattern(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  size: number,
  centerR: number,
  centerC: number
): void {
  for (let dr = -4; dr <= 4; dr += 1) {
    for (let dc = -4; dc <= 4; dc += 1) {
      const r = centerR + dr;
      const c = centerC + dc;
      if (r < 0 || r >= size || c < 0 || c >= size) {
        continue;
      }
      const dist = Math.max(Math.abs(dr), Math.abs(dc));
      const dark = dist !== 2 && dist !== 4;
      setFunctionModule(modules, isFunc, r, c, dark);
    }
  }
}

function drawAlignmentPattern(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  centerR: number,
  centerC: number
): void {
  for (let dr = -2; dr <= 2; dr += 1) {
    for (let dc = -2; dc <= 2; dc += 1) {
      const dist = Math.max(Math.abs(dr), Math.abs(dc));
      setFunctionModule(modules, isFunc, centerR + dr, centerC + dc, dist !== 1);
    }
  }
}

function drawFormatBits(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  size: number,
  mask: number
): void {
  const bits = computeFormatBits(mask);
  const bitAt = (idx: number) => ((bits >>> idx) & 1) !== 0;

  for (let i = 0; i <= 5; i += 1) {
    setFunctionModule(modules, isFunc, 8, i, bitAt(14 - i));
  }
  setFunctionModule(modules, isFunc, 8, 7, bitAt(8));
  setFunctionModule(modules, isFunc, 8, 8, bitAt(7));
  setFunctionModule(modules, isFunc, 7, 8, bitAt(6));
  for (let i = 0; i <= 5; i += 1) {
    setFunctionModule(modules, isFunc, 5 - i, 8, bitAt(5 - i));
  }

  for (let i = 0; i <= 6; i += 1) {
    setFunctionModule(modules, isFunc, size - 1 - i, 8, bitAt(14 - i));
  }
  for (let i = 0; i <= 7; i += 1) {
    setFunctionModule(modules, isFunc, 8, size - 8 + i, bitAt(7 - i));
  }
  setFunctionModule(modules, isFunc, size - 8, 8, true);
}

function drawVersionBits(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  size: number,
  version: number
): void {
  if (version < 7) {
    return;
  }
  const bits = computeVersionBits(version);
  for (let i = 0; i < 18; i += 1) {
    const dark = ((bits >>> i) & 1) !== 0;
    const a = Math.floor(i / 3);
    const b = size - 11 + (i % 3);
    setFunctionModule(modules, isFunc, b, a, dark);
    setFunctionModule(modules, isFunc, a, b, dark);
  }
}

function drawFunctionPatterns(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  spec: VersionSpec,
  size: number
): void {
  for (let i = 0; i < size; i += 1) {
    setFunctionModule(modules, isFunc, 6, i, i % 2 === 0);
    setFunctionModule(modules, isFunc, i, 6, i % 2 === 0);
  }

  drawFinderPattern(modules, isFunc, size, 3, 3);
  drawFinderPattern(modules, isFunc, size, 3, size - 4);
  drawFinderPattern(modules, isFunc, size, size - 4, 3);

  const coords = spec.alignment;
  for (let i = 0; i < coords.length; i += 1) {
    for (let j = 0; j < coords.length; j += 1) {
      const isTopLeft = i === 0 && j === 0;
      const isTopRight = i === 0 && j === coords.length - 1;
      const isBottomLeft = i === coords.length - 1 && j === 0;
      if (isTopLeft || isTopRight || isBottomLeft) {
        continue;
      }
      drawAlignmentPattern(modules, isFunc, coords[i], coords[j]);
    }
  }

  drawFormatBits(modules, isFunc, size, 0);
  drawVersionBits(modules, isFunc, size, spec.version);
}

function drawCodewords(
  modules: Uint8Array[],
  isFunc: Uint8Array[],
  size: number,
  codewords: Uint8Array
): void {
  let bitIdx = 0;
  const totalBits = codewords.length * 8;
  let upward = true;

  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) {
      right = 5;
    }
    for (let vert = 0; vert < size; vert += 1) {
      const r = upward ? size - 1 - vert : vert;
      for (let j = 0; j < 2; j += 1) {
        const c = right - j;
        if (isFunc[r][c]) {
          continue;
        }
        let dark = false;
        if (bitIdx < totalBits) {
          const cw = codewords[bitIdx >>> 3];
          dark = ((cw >>> (7 - (bitIdx & 7))) & 1) !== 0;
          bitIdx += 1;
        }
        modules[r][c] = dark ? 1 : 0;
      }
    }
    upward = !upward;
  }
}

function maskMatches(mask: number, r: number, c: number): boolean {
  switch (mask) {
    case 0:
      return (r + c) % 2 === 0;
    case 1:
      return r % 2 === 0;
    case 2:
      return c % 3 === 0;
    case 3:
      return (r + c) % 3 === 0;
    case 4:
      return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5:
      return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6:
      return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    default:
      return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
  }
}

function applyMask(
  base: Uint8Array[],
  isFunc: Uint8Array[],
  size: number,
  mask: number
): Uint8Array[] {
  const out = createMatrix(size);
  for (let r = 0; r < size; r += 1) {
    for (let c = 0; c < size; c += 1) {
      const val = base[r][c];
      out[r][c] = !isFunc[r][c] && maskMatches(mask, r, c) ? val ^ 1 : val;
    }
  }
  const funcCopy = isFunc.map((row) => new Uint8Array(row));
  drawFormatBits(out, funcCopy, size, mask);
  return out;
}

function countFinderPatternRuns(line: Uint8Array): number {
  let count = 0;
  for (let i = 0; i <= line.length - 11; i += 1) {
    const p1 =
      line[i] === 1 &&
      line[i + 1] === 0 &&
      line[i + 2] === 1 &&
      line[i + 3] === 1 &&
      line[i + 4] === 1 &&
      line[i + 5] === 0 &&
      line[i + 6] === 1 &&
      line[i + 7] === 0 &&
      line[i + 8] === 0 &&
      line[i + 9] === 0 &&
      line[i + 10] === 0;
    const p2 =
      line[i] === 0 &&
      line[i + 1] === 0 &&
      line[i + 2] === 0 &&
      line[i + 3] === 0 &&
      line[i + 4] === 1 &&
      line[i + 5] === 0 &&
      line[i + 6] === 1 &&
      line[i + 7] === 1 &&
      line[i + 8] === 1 &&
      line[i + 9] === 0 &&
      line[i + 10] === 1;
    if (p1 || p2) {
      count += 1;
    }
  }
  return count;
}

function computePenalty(matrix: Uint8Array[], size: number): number {
  let penalty = 0;

  for (let r = 0; r < size; r += 1) {
    const row = matrix[r];
    let runVal = row[0];
    let runLen = 1;
    for (let c = 1; c < size; c += 1) {
      if (row[c] === runVal) {
        runLen += 1;
      } else {
        if (runLen >= 5) {
          penalty += 3 + (runLen - 5);
        }
        runVal = row[c];
        runLen = 1;
      }
    }
    if (runLen >= 5) {
      penalty += 3 + (runLen - 5);
    }
    penalty += countFinderPatternRuns(row) * 40;
  }

  const colBuf = new Uint8Array(size);
  for (let c = 0; c < size; c += 1) {
    for (let r = 0; r < size; r += 1) {
      colBuf[r] = matrix[r][c];
    }
    let runVal = colBuf[0];
    let runLen = 1;
    for (let r = 1; r < size; r += 1) {
      if (colBuf[r] === runVal) {
        runLen += 1;
      } else {
        if (runLen >= 5) {
          penalty += 3 + (runLen - 5);
        }
        runVal = colBuf[r];
        runLen = 1;
      }
    }
    if (runLen >= 5) {
      penalty += 3 + (runLen - 5);
    }
    penalty += countFinderPatternRuns(colBuf) * 40;
  }

  for (let r = 0; r < size - 1; r += 1) {
    for (let c = 0; c < size - 1; c += 1) {
      const v = matrix[r][c];
      if (
        v === matrix[r][c + 1] &&
        v === matrix[r + 1][c] &&
        v === matrix[r + 1][c + 1]
      ) {
        penalty += 3;
      }
    }
  }

  let darkCount = 0;
  for (let r = 0; r < size; r += 1) {
    for (let c = 0; c < size; c += 1) {
      if (matrix[r][c] === 1) {
        darkCount += 1;
      }
    }
  }
  const total = size * size;
  const k = Math.floor(Math.abs(darkCount * 20 - total * 10) / total);
  penalty += k * 10;

  return penalty;
}

export function buildQrMatrix(text: string): Uint8Array[] | null {
  if (!text) {
    return null;
  }
  const bytes = new TextEncoder().encode(text);
  const spec = selectVersion(bytes.length);
  if (!spec) {
    return null;
  }

  const size = 17 + spec.version * 4;
  const dataCodewords = encodeDataCodewords(bytes, spec);
  const interleaved = interleaveCodewords(dataCodewords, spec);

  const base = createMatrix(size);
  const isFunc = createMatrix(size);
  drawFunctionPatterns(base, isFunc, spec, size);
  drawCodewords(base, isFunc, size, interleaved);

  let bestMatrix: Uint8Array[] | null = null;
  let bestPenalty = Number.POSITIVE_INFINITY;

  for (let mask = 0; mask < 8; mask += 1) {
    const candidate = applyMask(base, isFunc, size, mask);
    const score = computePenalty(candidate, size);
    if (score < bestPenalty) {
      bestPenalty = score;
      bestMatrix = candidate;
    }
  }

  return bestMatrix;
}

export function renderQrSvgData(text: string): QrSvgData | null {
  const matrix = buildQrMatrix(text);
  if (!matrix) {
    return null;
  }
  const size = matrix.length;
  const parts: string[] = [];

  for (let r = 0; r < size; r += 1) {
    const row = matrix[r];
    let c = 0;
    while (c < size) {
      if (row[c] === 1) {
        const start = c;
        while (c < size && row[c] === 1) {
          c += 1;
        }
        const run = c - start;
        parts.push(`M${start} ${r}h${run}v1h-${run}z`);
      } else {
        c += 1;
      }
    }
  }

  return {
    size,
    path: parts.join("")
  };
}
