// アプリのアイコンを、リポジトリ直下の icon.svg（Lucide の 24x24 の線画）から作る。
// 色は、画面と同じ @3pino/design-system の色（ダークの surface と accent）を、色相 HUE で出したもの。
// 使い方: npm run icons（= node scripts/make-icons.mjs）
// 必要なもの: inkscape（SVG を PNG にする）、npm install 済みの @tauri-apps/cli（PNG から各サイズ・ico・icns を作る）
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** 画面（src/app.css）の --hue と同じ値にする */
const HUE = 8;

const tool = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = join(tool, 'src-tauri', 'icons');
mkdirSync(out, { recursive: true });

/** oklch(L C h) を #rrggbb にする（sRGB の範囲に収める） */
function oklchToHex(L, C, h) {
  const a = C * Math.cos((h * Math.PI) / 180);
  const b = C * Math.sin((h * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const lin = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  const gamma = (x) => {
    const c = Math.max(0, Math.min(1, x));
    return c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;
  };
  return '#' + lin.map((v) => Math.round(gamma(v) * 255).toString(16).padStart(2, '0')).join('');
}

// design-system の tokens.css のダーク: --surface = oklch(0.21 0.015 hue)、--accent = oklch(0.74 0.13 hue)
const BG = oklchToHex(0.21, 0.015, HUE);
const FG = oklchToHex(0.74, 0.13, HUE);

// icon.svg の線画の中身（<svg> の中の要素）
const source = readFileSync(join(tool, '..', 'icon.svg'), 'utf8');
const inner = source.replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '').trim();

const svg = (body) => `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">\n${body}\n</svg>\n`;
const art = (offset, scale, color) =>
  `  <g transform="translate(${offset} ${offset}) scale(${scale})" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">\n    ${inner.replace(/\n\s*/g, '\n    ')}\n  </g>`;

// 角丸の正方形（デスクトップの通常のアイコン）
writeFileSync(join(out, 'app-icon.svg'), svg(`  <rect width="1024" height="1024" rx="224" fill="${BG}"/>\n${art(192, 640 / 24, FG)}`));
execFileSync('inkscape', [join(out, 'app-icon.svg'), '-o', join(out, 'app-icon.png'), '-w', '1024', '-h', '1024'], { stdio: 'ignore' });

// 各サイズの PNG・icon.ico・icon.icns。デスクトップだけなので、Android・iOS 用は捨てる
execFileSync('npx', ['tauri', 'icon', join(out, 'app-icon.png')], { cwd: tool, stdio: 'inherit', shell: process.platform === 'win32' });
for (const dir of ['android', 'ios']) rmSync(join(out, dir), { recursive: true, force: true });

// ブラウザのタブ・ウィンドウで使う小さなアイコン（背景なしの線画。明るい・暗いどちらの地でも見える中間の明るさ）
// 中間の明度（L 0.6）だと暗いパネルで濁って茶色っぽく見えるので、彩度を上げて明るめにする
// （トレイの SVG は currentColor でテーマの色を受けられないので、色を固定する）
const FAVICON = oklchToHex(0.7, 0.16, HUE);
const line = (body, color) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">\n  ${body.replace(/\n\s*/g, '\n  ')}\n</svg>\n`;
mkdirSync(join(tool, 'public'), { recursive: true });
writeFileSync(join(tool, 'public', 'icon.svg'), line(inner, FAVICON));

// fcitx5 のトレイ・状態表示エリアのアイコン。名前はアンダースコア（KDE は fcitx-xxx を Breeze の fcitx（ペンギン）に引いてしまう）。入力メソッドのロゴと、モードごとのロゴ（ひらがな・直接入力）。
// モードのロゴの線は ui-kit-web（@3pino/ui-kit-web の brandIcons.ts）を正とする。
// 直接入力は、オフだとわかるように彩度を落とした色にする。
const brand = readFileSync(join(tool, 'node_modules', '@3pino', 'ui-kit-web', 'src', 'brandIcons.ts'), 'utf8');
const logoBody = (name) => {
  const found = brand.match(new RegExp(`'${name}': \\{\\s*body: '([^']*)'`));
  if (!found) throw new Error(`${name} が ui-kit-web の brandIcons.ts にありません（版を確かめてください）`);
  return found[1].replace(/></g, '>\n<');
};
const DIRECT = oklchToHex(0.62, 0.005, HUE); // 色味を捨てた灰色（赤みを残すと茶色に見える）
const fcitx = join(tool, '..', 'adapters', 'fcitx5', 'icons');
mkdirSync(fcitx, { recursive: true });
writeFileSync(join(fcitx, 'fcitx_kakiume.svg'), line(inner, FAVICON));
writeFileSync(join(fcitx, 'fcitx_kakiume_hiragana.svg'), line(logoBody('kakiume-logo-hiragana'), FAVICON));
writeFileSync(join(fcitx, 'fcitx_kakiume_direct.svg'), line(logoBody('kakiume-logo-direct'), DIRECT));
console.log(`hue ${HUE}: 背景 ${BG}、線 ${FG}、ファビコン ${FAVICON}、直接入力 ${DIRECT}`);

// Windows の言語バー（タスクバーの入力モード）のアイコン。kakiume_tsf.dll にリソースとして入れる（adapters/windows/kakiume.rc）。
// タスクバーが明るい・暗いテーマで色を変える。大きさは、画面の拡大率ごとに LoadImage が近いものを選ぶ。
const winIcons = join(tool, '..', 'adapters', 'windows', 'icons');
mkdirSync(winIcons, { recursive: true });
const ICO_SIZES = [16, 20, 24, 32, 40, 48, 64];
const GRAY_ON_DARK = oklchToHex(0.8, 0.005, HUE);
const GRAY_ON_LIGHT = oklchToHex(0.45, 0.005, HUE);
const ON_DARK = oklchToHex(0.8, 0.12, HUE);
const ON_LIGHT = oklchToHex(0.5, 0.16, HUE);
/** PNG を並べた .ico（Vista 以降で読める） */
function ico(pngs) {
  const head = Buffer.alloc(6 + 16 * pngs.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(pngs.length, 4);
  let offset = head.length;
  pngs.forEach(({ size, data }, i) => {
    const at = 6 + 16 * i;
    head.writeUInt8(size, at);
    head.writeUInt8(size, at + 1);
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(data.length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += data.length;
  });
  return Buffer.concat([head, ...pngs.map((p) => p.data)]);
}
const tmp = join(tool, 'node_modules', '.cache', 'kakiume-ico');
mkdirSync(tmp, { recursive: true });
for (const [name, body, color] of [
  ['mode_hiragana_dark', logoBody('kakiume-logo-hiragana'), ON_DARK],
  ['mode_hiragana_light', logoBody('kakiume-logo-hiragana'), ON_LIGHT],
  ['mode_direct_dark', logoBody('kakiume-logo-direct'), GRAY_ON_DARK],
  ['mode_direct_light', logoBody('kakiume-logo-direct'), GRAY_ON_LIGHT],
]) {
  writeFileSync(join(tmp, `${name}.svg`), line(body, color));
  const pngs = ICO_SIZES.map((size) => {
    const png = join(tmp, `${name}_${size}.png`);
    execFileSync('inkscape', [join(tmp, `${name}.svg`), '-o', png, '-w', String(size), '-h', String(size)], { stdio: 'ignore' });
    return { size, data: readFileSync(png) };
  });
  writeFileSync(join(winIcons, `${name}.ico`), ico(pngs));
}
