// Rust 側（src-tauri/src/commands.rs）の呼び出し。ファイルを読み書きするのは Rust だけ。
import { invoke } from '@tauri-apps/api/core';

export type Page = 'history' | 'dictionary' | 'romaji' | 'symbols' | 'bindings' | 'modes' | 'conversion' | 'settings';

export type Paths = {
  settings: string | null;
  learning: string | null;
  userDictionary: string | null;
  dictionary: string | null;
  dictionaries: string[];
  dictionariesDir: string | null;
  symbols: string | null;
  /** settings.jsonc を読めなかった理由 */
  error: string | null;
};

export type Start = {
  page: Page;
  /** `--register` のとき。単語を 1 つ登録する小さなウィンドウだけを出す */
  register: { reading: string; surface: string } | null;
  paths: Paths;
  posLabels: string[];
};

export type Layout = 'romaji' | 'kana';

/** 初期設定の状態（src-tauri/src/onboarding.rs） */
export type OnboardingState = {
  /** 初期設定が終わっていない: 自分で開き、ファイルを書く */
  first: boolean;
  windows: boolean;
  /** 半角/全角キーが無い */
  englishKeyboard: boolean;
  /** 別の表を使っているなら null */
  layout: Layout | null;
  dictionary: boolean;
  model: boolean;
  /** 初期設定で選んだ切り替えキー */
  toggle: string | null;
};

/** 入力方式の状態（src-tauri/src/ime_setup.rs） */
export type Ime = {
  added: boolean;
  /** KDE（Wayland）で Fcitx 5 が無効 */
  fcitxDisabled: boolean;
};

/** settings.jsonc の `keyevent` のスクリプトと、IME が読み込めない理由（読み込めるなら `error` は null） */
export type KeyScript = {
  name: string;
  path: string;
  error: {
    kind: 'syntax' | 'load' | 'missing';
    line: number | null;
    /** ファイルのその行 */
    source: string | null;
    message: string;
  } | null;
};

export type CommitPart = { reading: string; surface: string; manual: boolean };
export type CommitEntry = { before: string | null; reading: string; surface: string; manual: boolean };
export type Commit = { id: string; reading: string; surface: string; parts: CommitPart[]; entries: CommitEntry[] };
export type History = { commits: Commit[]; paused: boolean };

export type Word = { reading: string; surface: string; pos: string; comment: string };
/** `complete`: the file is there with its first line: it is not empty, broken or half written */
export type UserDictionary = { words: Word[]; skipped: number; complete: boolean };

/**
 * romaji.tsv の 1 行。`rules` の行は、カンマで区切った項目の n 番目どうしが 1 つの規則（`KA,KI  か,き`）。
 * 各項目はファイルに書かれたとおり（エスケープを含む）。`edited` の行は、この項目から書き直す
 */
export type LineText = {
  /** `section` は `[[romaji]]`・`[[final]]`（末尾の規則）の行 */
  kind: 'blank' | 'comment' | 'heading' | 'section' | 'setting' | 'rules';
  text: string;
  keys: string[];
  /** 確定文字（4・5 列の行）。キーごとに 1 つ（空はなし）。以前の版が残した編集には無い */
  confirmed?: string[];
  /** 確定文字の読み。キーごとに 1 つ（空は指定なし） */
  readings?: string[];
  /** キーごとに 1 つ（ファイルが全部に同じ 1 つとしているときは、読むときにキーごとにする） */
  outputs: string[];
  /** キーごとに 1 つ（空は「次の入力なし」）。書くとき、全部同じなら 1 つにまとめる */
  pendings: string[];
  /** `@fixed`・`@reading=かんじ`（`@` を含む） */
  options: string[];
  /** 行末のコメント（`# メモ`）。なければ空 */
  comment: string;
  /** `[[final]]` のない表に足して見せる見出しの行だけ: 入れた規則の行（`final` のファイルのもの） */
  inherited?: string[];
  edited: boolean;
};
/** `stamp`: ファイルの更新の印（外で変わったかを見分ける） */
export type RomajiFile = { path: string; stamp: string; lines: LineText[] };
/** 切り替えられる文字変換表。`name` は settings.jsonc に書く名前（ファイル名） */
export type RomajiTable = { name: string; current: boolean };
/** キーの名前と、それが表す文字（`At` は `@`） */
export type KeyName = { name: string; glyph: string | null };

export type SymbolSection = 'candidates' | 'autocursor' | 'pairs';
export type SymbolLineText = {
  kind: 'blank' | 'comment' | 'heading' | 'section' | 'items';
  section: SymbolSection | '';
  text: string;
  items: string[];
  edited: boolean;
};
export type SymbolTable = { name: string; current: boolean };
export type SymbolsFile = { path: string; stamp: string; lines: SymbolLineText[] };

export type BindingContext = 'input' | 'conversion' | 'imeoff';
/** bindings.tsv の 1 行。`binding` の行が割り当て（context・キー・コマンド）。`edited` の行は、この項目から書き直す。
 * `standard` はファイルにない標準の番号キーで、書き出さない */
export type BindingLineText = {
  kind: 'blank' | 'comment' | 'binding' | 'standard';
  text: string;
  context: BindingContext | '';
  keys: string;
  command: string;
  edited: boolean;
};
export type BindingTable = { name: string; current: boolean };
export type BindingsFile = { path: string; stamp: string; lines: BindingLineText[] };

export type CaseRule = 'exact' | 'upper' | 'ignore';
/** モードの表（special-characters/<名前>.tsv）の 1 行。`row` が読みと文字の組。`edited` の行は、この項目から書き直す */
export type ModeLine = { kind: 'row' | 'other'; text: string; reading: string; surface: string; edited: boolean };
/** `autoCommit`・`case` の null は既定値、`files` の null はモード自身の表（`lines`） */
export type ModeItem = {
  name: string;
  autoCommit: boolean | null;
  case: CaseRule | null;
  files: string[] | null;
  lines: ModeLine[];
};
export type ModesData = { autoCommit: boolean; case: CaseRule; modes: ModeItem[] };
/** `stamp`: 外で変わったかを見分ける印 */
export type ModesPage = { data: ModesData; stamp: string };
export type BundledTable = { name: string; lines: ModeLine[] };

export type ConversionBackend = 'zenz' | 'dictionary';
export type ConversionModelVersion = 'v3.2';
export type ConversionOptions = {
  backend: ConversionBackend;
  model: string;
  modelResolved: string;
  modelExists: boolean;
  modelVersion: ConversionModelVersion;
  inferenceLimit: number;
  candidates: number;
  threads: number;
  gpuLayers: number;
  margin: number;
  liveWindow: number;
  liveContext: number;
  english: boolean;
  numbers: boolean;
};
export type ExtraDictionary = {
  id: string;
  name: string;
  description: string;
  relativePath: string;
  resolvedPath: string;
  installed: boolean;
  enabled: boolean;
};
export type CustomDictionary = {
  name: string;
  relativePath: string;
  resolvedPath: string;
  enabled: boolean;
};
export type CustomTsvInput = {
  path?: string;
  name?: string;
  content?: string;
};
export type CustomTsvInfo = {
  name: string;
  entries: number;
};
export type ConversionPageState = {
  settingsPath: string | null;
  settingsExists: boolean;
  editable: boolean;
  dictionaryPath: string | null;
  dictionaryExists: boolean;
  dictionaryHasPos: boolean | null;
  customDictionariesDir?: string | null;
  extraDictionaries: ExtraDictionary[];
  customDictionaries?: CustomDictionary[];
  options: ConversionOptions;
};
export type ConversionProgress = {
  task: string;
  stage: 'download' | 'compile' | 'configure' | 'done';
  message: string;
  current: number;
  total: number | null;
};

export const api = {
  start: () => invoke<Start>('start'),
  /** 学習が無効なら null */
  historyLoad: () => invoke<History | null>('history_load'),
  historyForget: (id: string) => invoke<void>('history_forget', { id }),
  historyClear: () => invoke<void>('history_clear'),
  historySetPaused: (paused: boolean) => invoke<void>('history_set_paused', { paused }),
  /** ユーザー辞書が無効なら null */
  dictionaryLoad: () => invoke<UserDictionary | null>('dictionary_load'),
  /** 語ごとの、保存できない理由（できるなら null） */
  dictionaryCheck: (words: Word[]) => invoke<(string | null)[]>('dictionary_check', { words }),
  dictionarySave: (words: Word[]) => invoke<void>('dictionary_save', { words }),
  dictionaryRegister: (word: Word) => invoke<void>('dictionary_register', { word }),
  /** 辞書に品詞表があるか。辞書の設定がなければ null */
  dictionaryHasPos: () => invoke<boolean | null>('dictionary_has_pos'),
  /** settings.jsonc に文字変換表（romaji）がなければ null */
  romajiLoad: () => invoke<RomajiFile | null>('romaji_load'),
  /** 保存できない理由（できるなら null） */
  romajiKeyNames: () => invoke<KeyName[]>('romaji_key_names'),
  romajiCheck: (lines: LineText[]) => invoke<string | null>('romaji_check', { lines }),
  romajiSave: (lines: LineText[]) => invoke<void>('romaji_save', { lines }),
  /** いまのファイルの更新の印（読み込んだときの `stamp` と違えば、外で変わっている）。指定がなければ null */
  romajiStamp: () => invoke<string | null>('romaji_stamp'),
  /** ファイルを、OS の既定のプログラムで開く */
  romajiOpen: () => invoke<void>('romaji_open'),
  /** 使える文字変換表（設定フォルダの .tsv で、表として読めるもの） */
  romajiTables: () => invoke<RomajiTable[]>('romaji_tables'),
  /** 使う表を切り替える（settings.jsonc の romaji を書き換える）。再読み込みは呼び出し側で行う */
  romajiSelect: (name: string) => invoke<void>('romaji_select', { name }),
  /** settings.jsonc に symbols がなければ null */
  symbolsLoad: () => invoke<SymbolsFile | null>('symbols_load'),
  symbolsDefault: () => invoke<SymbolLineText[]>('symbols_default'),
  symbolsCheck: (lines: SymbolLineText[]) => invoke<string | null>('symbols_check', { lines }),
  symbolsSave: (lines: SymbolLineText[]) => invoke<void>('symbols_save', { lines }),
  symbolsStamp: () => invoke<string | null>('symbols_stamp'),
  symbolsOpen: () => invoke<void>('symbols_open'),
  /** 使える記号表（設定フォルダの .tsv で、記号表として読めるもの） */
  symbolsTables: () => invoke<SymbolTable[]>('symbols_tables'),
  /** 使う記号表を切り替える（settings.jsonc の symbols を書き換える）。再読み込みは呼び出し側で行う */
  symbolsSelect: (name: string) => invoke<void>('symbols_select', { name }),
  symbolsEnable: () => invoke<void>('symbols_enable'),
  /** settings.jsonc に bindings がなければ（標準の割り当てを使っているので）null */
  bindingsLoad: () => invoke<BindingsFile | null>('bindings_load'),
  /** 標準の割り当て（ファイルを使わないとき、見せるもの） */
  bindingsDefault: () => invoke<BindingLineText[]>('bindings_default'),
  /** ファイルに書かなくても効く番号キー（`standard` の行） */
  bindingsStandard: () => invoke<BindingLineText[]>('bindings_standard'),
  /** コマンドの名前（ドキュメントの順） */
  bindingsCommands: () => invoke<{ name: string }[]>('bindings_commands'),
  /** 保存できない理由（できるなら null） */
  bindingsCheck: (lines: BindingLineText[]) => invoke<string | null>('bindings_check', { lines }),
  bindingsSave: (lines: BindingLineText[]) => invoke<void>('bindings_save', { lines }),
  bindingsStamp: () => invoke<string | null>('bindings_stamp'),
  bindingsOpen: () => invoke<void>('bindings_open'),
  /** 使える割り当てのファイル（設定フォルダの .tsv で、割り当てとして読めるもの） */
  bindingsTables: () => invoke<BindingTable[]>('bindings_tables'),
  /** 使うファイルを切り替える（settings.jsonc の bindings を書き換える）。再読み込みは呼び出し側で行う */
  bindingsSelect: (name: string) => invoke<void>('bindings_select', { name }),
  /** 標準の割り当てから bindings.tsv を作って（なければ）、settings.jsonc の bindings に書く */
  bindingsEnable: () => invoke<void>('bindings_enable'),
  /** 指定がなければ（同梱のスクリプトを使う）null */
  keyeventCheck: () => invoke<KeyScript | null>('keyevent_check'),
  keyeventOpen: () => invoke<void>('keyevent_open'),
  modesLoad: () => invoke<ModesPage>('modes_load'),
  modesStamp: () => invoke<string | null>('modes_stamp'),
  /** 保存できない理由（できるなら null） */
  modesCheck: (data: ModesData) => invoke<string | null>('modes_check', { data }),
  modesSave: (data: ModesData) => invoke<void>('modes_save', { data }),
  /** 付属の表 */
  modesBundled: () => invoke<BundledTable[]>('modes_bundled'),
  /** 設定フォルダの、モードに指定できる辞書と表 */
  modesFiles: () => invoke<string[]>('modes_files'),
  modesOpen: (name: string) => invoke<void>('modes_open', { name }),
  conversionLoad: () => invoke<ConversionPageState>('conversion_load'),
  conversionSave: (options: ConversionOptions) => invoke<ConversionPageState>('conversion_save', { options }),
  conversionInstallMozc: () => invoke<ConversionPageState>('conversion_install_mozc'),
  conversionInstallExtraDictionary: (id: string) =>
    invoke<ConversionPageState>('conversion_install_extra_dictionary', { id }),
  conversionRemoveExtraDictionary: (id: string) =>
    invoke<ConversionPageState>('conversion_remove_extra_dictionary', { id }),
  conversionSetDictionaryEnabled: (target: string, enabled: boolean) =>
    invoke<ConversionPageState>('conversion_set_dictionary_enabled', { target, enabled }),
  conversionValidateCustomTsv: (input: CustomTsvInput) =>
    invoke<CustomTsvInfo>('conversion_validate_custom_tsv', { input }),
  conversionSaveCustomDictionaries: (adds: CustomTsvInput[], removals: string[]) =>
    invoke<ConversionPageState>('conversion_save_custom_dictionaries', { adds, removals }),
  conversionOpenCustomDictionariesFolder: () =>
    invoke<void>('conversion_open_custom_dictionaries_folder'),
  conversionInstallZenz: (variant: ConversionModelVersion) =>
    invoke<ConversionPageState>('conversion_install_zenz', { variant }),
  /**
   * 更新した IME を読み込ませる（Linux: fcitx5 の再起動）。`manual`: できなかった。保存した内容は IME が自分で読み直すので、
   * 保存の後には呼ばない
   */
  reloadIme: () => invoke<'done' | 'manual'>('reload_ime'),
  /** Names the update a running fcitx5 has not taken yet; null when none, and on Windows */
  imeStale: () => invoke<string | null>('ime_stale'),
  openSettings: (target: 'folder' | 'file') => invoke<void>('open_settings', { target }),
  onboardingState: () => invoke<OnboardingState>('onboarding_state'),
  onboardingLayout: (layout: Layout) => invoke<OnboardingState>('onboarding_layout', { layout }),
  onboardingToggle: (key: string) => invoke<OnboardingState>('onboarding_toggle', { key }),
  onboardingFinish: () => invoke<void>('onboarding_finish'),
  imeState: () => invoke<Ime>('ime_state'),
  imeAdd: () => invoke<Ime>('ime_add'),
  imeEnableFcitx: () => invoke<Ime>('ime_enable_fcitx'),
  /** 入力方式を手で設定する画面を開く */
  imeSettings: () => invoke<void>('ime_settings'),
  quit: () => invoke<void>('quit'),
};

export function errorText(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
