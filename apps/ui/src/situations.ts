/**
 * Situation flags — the "loud" profile tags that get a bordered badge on a tile
 * and a dedicated filter on the board.
 *
 * Kept in one place so the tile renderer and the saved-view filter can never
 * drift apart on which tags count as a situation.
 */
export const SITUATION: Record<string, string> = {
  comportement_sensitive: 'sit-danger',
  fin_de_vie: 'sit-eol',
  vip: 'sit-vip',
  secured: 'sit-secured',
  guarded: 'sit-guarded',
};

export const SITUATION_CODES: string[] = Object.keys(SITUATION);
