/** 絞り込みの文字を、どれかの文字列が含んでいるか（空なら全部。大小文字は区別しない） */
export function matches(filter: string, texts: readonly string[]): boolean {
  const query = filter.trim().toLowerCase();
  return query === '' || texts.some((text) => text.toLowerCase().includes(query));
}
