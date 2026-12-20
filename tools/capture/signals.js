'use strict';

const SEEN = [
  /media\/seen|reels\/seen|\/seen\/?(\?|$)/i,
  /mark_?(as_?)?(seen|read)|inbox_seen|mark_su_seen/i,
  /Seen(Mutation|State)?\b/,
  /MarkThreadAsRead|ReadReceipt/i,
  /RegisterInRecentSearches|recent_searches\/(register|add)/i,
  /ScreenTime|time_?spent|TimeSpent/i,
  /unified_cvc|video_?view|log_?view|view_?count.*(Mutation|log)|Impression/i,
  /Watch(ed|Time)|PlayCount.*Mutation|playback.*(log|report)/i,
];

const LOG = [
  /\/ajax\/(bz|qm|bnzai)\b/i,
  /\/logging(\/|_client_events)|falco|banzai/i,
  /\/(tr|pixel)\/?(\?|$)/i,
  /Logg(er|ing)|Telemetry|QPL|Falco/,
];

const CARRIED = /\b(feed_view_info|seen_reels|client_view_state_media_list|organic_item_ids|unified_cvc|seen_state|viewed_media_ids|seen_media_ids|session_impressions|impression_token|time_spent(_ms)?|watch_time(_ms)?|view_info|tray_user_ids|entry_point_index)\b/g;

const GRAPHQL = /^\/(api\/graphql|graphql\/query|ads\/igwww_ads_graphql)\/?$/;

function header(event, wanted) {
  for (const [name, value] of Object.entries(event.requestHeaders || {})) {
    if (name.toLowerCase() === wanted) return value;
  }
  return '';
}

function friendlyName(event) {
  const named = header(event, 'x-fb-friendly-name') || event.friendly;
  if (named) return named;
  const post = typeof event.postData === 'string' ? event.postData : '';
  const field = /(?:^|&)fb_api_req_friendly_name=([^&]*)/.exec(post);
  return field ? decodeURIComponent(field[1]) : '';
}

function pathOf(url) {
  try { return new URL(url).pathname; } catch { return ''; }
}

function signalOf(event) {
  const name = friendlyName(event);
  const path = pathOf(event.url || '');
  const post = typeof event.postData === 'string' ? event.postData : '';
  const out = {};
  let readable = post;
  try { readable = decodeURIComponent(post.replace(/\+/g, ' ')); } catch { }
  const carried = [...new Set((readable.match(CARRIED) || []))];
  if (carried.length) out.carries = carried;

  const what = `${name} ${path}`;
  const sends = (event.method || 'GET') !== 'GET';
  if ((sends || /Mutation$/.test(name)) && !/Query$/.test(name) && SEEN.some(re => re.test(what))) out.signal = 'seen';
  else if (LOG.some(re => re.test(what))) out.signal = 'log';
  else if (/Mutation$/.test(name)) out.signal = 'mutation';
  else if (sends && !GRAPHQL.test(path)) out.signal = 'rest-post';
  return out;
}

module.exports = { signalOf, friendlyName, GRAPHQL };
