// Checks of the redaction, of the read-only net and its likes opening, of the
// click rules and their reload, and of summarize.js, with Node's own runner:
//
//     node --test tools/capture/check.js
//
// Nothing here opens a browser or a socket (summarize.js runs as a child on
// a file written here). The last check reads every request of the
// recordings under out/ when there are any (names and paths only) and fails
// if the net would let one of their writes out.
'use strict';

const test = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');
const os = require('os');
const { execFileSync } = require('child_process');
const { clean, learnFields, parseArgs, redactHeaders } = require('./record');
const {
  decide, refusedPath, siteOf, LikeGate, likeOf, describePlayReports, PLAY_REPORTS,
} = require('./net');
const { judgeClick, judgePoint, judgeKey, refusedName } = require('./clicks');
const { Rules, floorBreak } = require('./driving');
const { lines, useSalt, jsonLine, learn, scrubKnown } = require('./sanitize');

const CONTEXT = 'AWq3H7xYtZ0pLmN4sVb8cDe1fGh2iJk5lMn6oPq9rSt-uVw_xYz';
const TOKEN = 'eyJ2ZXJzaW9uIjo1LCJwYXlsb2FkIjp7ImlzX2FuYWx5dGljc190cmFja2VkIjp0cnVlfX0=';

test('the two-factor context and the tracking tokens never reach the file', () => {
  const route = `/accounts/login/two_step_verification/?next=%2F&encrypted_context=${CONTEXT}`;
  const post = `route_url=${encodeURIComponent(route)}&__a=1&variables=` +
    encodeURIComponent(JSON.stringify({ input: { tracking_token: TOKEN, media_id: '1' } }));
  learnFields(`https://www.instagram.com${route}`);
  learnFields(post);
  const events = [
    { kind: 'nav', url: `https://www.instagram.com${route}` },
    { kind: 'req', url: 'https://www.instagram.com/ajax/navigation/', page: `https://www.instagram.com${route}`, postData: post },
    { kind: 'api', url: 'https://www.instagram.com/api/graphql', requestHeaders: { Referer: `https://www.instagram.com${route}` },
      postData: post, body: JSON.stringify({ data: { items: [{ organic_tracking_token: TOKEN, logging_info_token: 'AI@abcdefgh12345678' }] } }) },
    { kind: 'doc', url: 'https://www.instagram.com/', body: `<script>{\\"tracking_token\\":\\"${TOKEN}\\",\\"x\\":1}</script>` },
    { kind: 'user', page: `https://www.instagram.com${encodeURIComponent(route)}` },
    { kind: 'console', text: `see %22encrypted_context%22%3A%22${CONTEXT}%22` },
  ];
  for (const event of events) {
    const written = JSON.stringify(clean(event));
    assert.ok(!written.includes(CONTEXT.slice(0, 20)), `encrypted_context left in ${written}`);
    assert.ok(!written.includes(TOKEN.slice(0, 20)), `a tracking token left in ${written}`);
    assert.ok(!written.includes('abcdefgh12345678'), `logging_info_token left in ${written}`);
  }
  const nav = clean({ kind: 'nav', url: `https://www.instagram.com${route}` });
  assert.match(nav.url, /encrypted_context=<redacted/, 'where the context traveled is still told');
});

test('the page config\'s response token and its LSD never reach the file', () => {
  const SECRET = 'Qx7rT2mVb9KpL4sWz8NcY1dF6gHj3aE0';
  const ENCRYPTED = 'AY9xZ2wV8uT7sR6qP5oN4mL3kJ2iH1gF0eD9cB8aZ7yX6wV5uT4sR3qP2oN1mL0kJ9iH8gF7eD6cB5aZ4yX3wV2uT1sR0qP9oN8m';
  const LSD = 'AVq8Zx3Lm9KdP2rT';
  const config = `["MRequestConfig",[],{"dtsg":{"token":"x","valid_for":86400},"lsd":"${LSD}","checkResponseToken":true,` +
    `"ajaxResponseToken":{"secret":"${SECRET}","encrypted":"${ENCRYPTED}"}},1]`;
  const events = [
    { kind: 'doc', url: 'https://www.instagram.com/', body: `<script>${JSON.stringify(config).slice(1, -1)}</script>` },
    { kind: 'doc', url: 'https://www.instagram.com/', body: `<script>${config}</script>` },
    { kind: 'api', url: 'https://www.instagram.com/ajax/bulk-route-definitions/', postData: 'a=1', body: `for (;;);{"payload":${config}}` },
  ];
  for (const event of events) {
    const written = JSON.stringify(clean(event));
    for (const value of [SECRET, ENCRYPTED.slice(0, 40), LSD]) assert.ok(!written.includes(value), `${value.slice(0, 8)} left in ${written}`);
    assert.match(written, /checkResponseToken/, 'the rest of the config stays');
  }
});

const SITE = siteOf();
const gql = (name, extra = {}) => ({
  method: 'POST', url: 'https://www.instagram.com/api/graphql',
  headers: name ? { 'X-FB-Friendly-Name': name, ...extra.headers } : { ...extra.headers },
  postData: `av=1&fb_api_req_friendly_name=${name || ''}&doc_id=${extra.doc || '1'}&variables=%7B%7D`,
});
const rest = (url, method = 'POST') => ({ method, url, headers: {}, postData: 'a=1' });

test('reads and telemetry go out; writes, seen calls and unknown calls are held', () => {
  const passes = [
    gql('PolarisProfilePageContentQuery'),
    gql('PolarisStoriesV3TrayContainerQuery'),
    gql('PolarisClipsTabDesktopPaginationQuery'),
    { ...gql('PolarisFeedRootPaginationCachedQuery_subscribe'), url: 'https://www.instagram.com/graphql/query' },
    rest('https://www.instagram.com/api/v1/friendships/show_many/'),
    rest('https://www.instagram.com/ajax/bz'),
    rest('https://www.instagram.com/ajax/navigation/'),
    rest('https://www.instagram.com/ajax/bulk-route-definitions/'),
    rest('https://www.instagram.com/video/unified_cvc/'),
    rest('https://graph.instagram.com/logging_client_events'),
    rest('https://www.facebook.com/ajax/qm/'),
    rest('https://www.instagram.com/async/wbloks/fetch/?appid=com.bloks.www.ig.about_this_account&type=app'),
    rest('https://www.instagram.com/async/wbloks/fetch/?appid=com.instagram.privacy.activity_center.liked_media_screen'),
    rest('https://www.instagram.com/api/v1/users/web_profile_info/?username=x', 'GET'),
    gql('IGDBadgeCountOffMsysQuery'),
    gql('IGDChatTabsJewelOffMsysQuery'),
  ];
  for (const req of passes) assert.ok(decide(req).pass, `held: ${req.url} ${req.headers['X-FB-Friendly-Name'] || ''} ${decide(req).why}`);
  const held = [
    [gql('usePolarisLikeMediaXIGLikeMutation'), 'write'],
    [gql('usePolarisFollowMutation'), 'write'],
    [gql('usePolarisCreateMediaRepostMutation'), 'write'],
    [gql('PolarisStoriesV3SeenMutation'), 'seen'],
    [gql('usePolarisRegisterInRecentSearchesMutation'), 'write'],
    [gql('', { doc: '26234228992942885' }), 'seen'],
    [gql('', { doc: '9999' }), 'unknown'],
    [gql('SomethingNew', { doc: '27182485238052618' }), 'write'],
    [{ ...gql('PolarisSomeQuery', { headers: { 'X-Root-Field-Name': 'xig_media_like' } }), url: 'https://www.instagram.com/graphql/query' }, 'write'],
    [gql('usePolarisPostFastOptionCopyLinkShareIdsQuery'), 'write'],
    [rest('https://www.instagram.com/api/v1/news/inbox_seen/'), 'write'],
    [rest('https://www.instagram.com/api/v1/web/comments/1/add/'), 'write'],
    [rest('https://www.instagram.com/api/v1/media/1/seen/'), 'seen'],
    [rest('https://www.instagram.com/web/likes/1/like/'), 'unknown'],
    [rest('https://www.instagram.com/async/wbloks/fetch/?appid=com.bloks.www.ig.report&type=app'), 'unknown'],
    [rest('https://www.instagram.com/async/wbloks/fetch/?appid=com.instagram.privacy.activity_center.story_replies_next_action_handler'), 'unknown'],
    [rest('https://www.facebook.com/instagram/login_sync/update/'), 'unknown'],
    [rest('https://www.instagram.com/accounts/logout/', 'GET'), 'write'],
    [rest('https://www.instagram.com/api/v1/x/', 'DELETE'), 'write'],
    [gql('IGDThreadDetailQuery'), 'message'],
    [gql('IGDChatTabRootOffMsysQuery'), 'message'],
    [gql('IGDChatTabsContentOffMsysQuery'), 'message'],
    [gql('IGDInboxTrayQuery'), 'message'],
    [gql('PolarisDirectInboxQuery'), 'message'],
    [rest('https://www.instagram.com/api/v1/direct_v2/threads/1/', 'GET'), 'message'],
  ];
  for (const [req, cls] of held) {
    const verdict = decide(req);
    assert.ok(!verdict.pass, `let out: ${req.url} ${req.headers['X-FB-Friendly-Name'] || ''}`);
    assert.strictEqual(verdict.class, cls, `${req.url} ${req.headers['X-FB-Friendly-Name'] || ''}: ${verdict.why}`);
  }
});

test('a GraphQL read whose form repeats a key, or names its query another way, is held', () => {
  const read = gql('PolarisProfilePageContentQuery');
  assert.ok(decide(read).pass);
  for (const postData of [`${read.postData}&doc_id=27030919246576984`, `${read.postData}&variables=%7B%7D`,
    `${read.postData}&fb_api_req_friendly_name=usePolarisFollowMutation`, read.postData.replace(/doc_id=\d+/, 'query_id=27030919246576984'),
    `${read.postData}&queries=x`, `${read.postData}&batch_name=x`, `${read.postData}&method=POST`]) {
    const verdict = decide({ ...read, postData });
    assert.ok(!verdict.pass && verdict.class === 'unknown', `${postData}: ${verdict.why}`);
  }
});

test('--let-seen lets a story seen through and nothing else', () => {
  assert.ok(decide(gql('PolarisStoriesV3SeenMutation'), { letSeen: true }).pass);
  assert.ok(!decide(gql('usePolarisLikeMediaXIGLikeMutation'), { letSeen: true }).pass);
  assert.ok(!decide(rest('https://www.instagram.com/api/v1/news/inbox_seen/'), { letSeen: true }).pass);
});

test('a loopback test site is judged by the same paths', () => {
  const site = siteOf('http://127.0.0.1:8765');
  assert.ok(decide({ ...gql('ReadQuery'), url: 'http://127.0.0.1:8765/api/graphql' }, { site }).pass);
  assert.ok(!decide({ ...gql('WriteMutation'), url: 'http://127.0.0.1:8765/api/graphql' }, { site }).pass);
  assert.ok(!decide(rest('http://localhost:8765/api/graphql'), { site }).pass, 'another host is off the site');
  assert.strictEqual(refusedPath('/explore/', site), null);
  assert.match(refusedPath('https://www.instagram.com/', site), /off the site/);
});

test('names that say a write or a message are refused, in English and Spanish', () => {
  for (const name of ['Follow', 'Following', 'Follow Back', 'Unfollow', 'Requested', 'Like', 'Unlike', 'Save',
    'Remove', 'Post', 'Reply', 'Share', 'Send', 'Message', 'Messages', 'Block', 'Restrict', 'Mute', 'Report',
    'Delete', 'Edit profile', 'Add to story', 'Create', 'New post', 'Log out', 'Switch accounts', 'Accept',
    'Confirm', 'Turn On', 'Allow all cookies', 'Repost', 'Not interested', 'Copy link',
    'Seguir', 'Siguiendo', 'Dejar de seguir', 'Solicitado', 'Me gusta', 'Ya no me gusta', 'Guardar', 'Eliminar',
    'Publicar', 'Responder', 'Compartir', 'Enviar', 'Mensaje', 'Bloquear', 'Restringir', 'Silenciar',
    'Denunciar', 'Editar perfil', 'Añadir a tu historia', 'Crear', 'Nueva publicación', 'Cerrar sesión',
    'Cambiar de cuenta', 'Aceptar', 'Confirmar', 'Activar', 'Permitir', 'Copiar enlace']) {
    assert.ok(refusedName(name), `not refused: ${name}`);
    assert.ok(judgeClick([{ role: 'button', words: name }]), `click not refused: ${name}`);
  }
  for (const name of ['Followers', '1,204 followers', 'View replies (3)', 'Comment', 'Saved', 'Tagged',
    'Seguidores', 'Seguidos', 'Ver respuestas', 'Comentar', 'Guardado', 'Not now', 'Close', 'Next', 'Home',
    'Search', 'Explore', 'Reels', 'Highlights', 'More options', 'Liked by many']) {
    assert.strictEqual(refusedName(name), null, `refused: ${name}`);
  }
  assert.ok(judgeClick([{ role: 'button', words: '❤️' }]), 'an emoji alone is a reaction');
  assert.ok(judgeClick([{ role: 'button', words: '' }]), 'a control nothing names');
  assert.ok(judgeClick([{ role: 'switch', words: 'Private account' }]));
  assert.ok(judgeClick([{ role: 'button', words: 'Done', submitsText: true }]));
});

test('a link is judged by where it goes', () => {
  assert.strictEqual(judgeClick([{ role: 'link', isLink: true, href: 'https://www.instagram.com/p/abc/', words: 'Photo by someone who says follow me' }]), null);
  for (const href of ['https://www.instagram.com/direct/inbox/', 'https://www.instagram.com/accounts/edit/',
    'https://www.instagram.com/create/style/', 'https://www.instagram.com/challenge/', 'https://l.instagram.com/?u=x',
    'https://www.facebook.com/', 'https://www.instagram.com/accounts/logout/']) {
    assert.ok(judgeClick([{ role: 'link', isLink: true, href, words: 'x' }]), `not refused: ${href}`);
  }
  assert.ok(judgeClick([
    { role: 'img', words: 'heart' },
    { role: 'button', words: 'Like' },
  ]), 'a control holding the point is judged too');
});

test('the command line refuses options that do not hold together', () => {
  assert.throws(() => parseArgs(['--no-pace']), /test-site/);
  assert.throws(() => parseArgs(['--test-site', 'https://www.instagram.com/']), /loopback/);
  assert.throws(() => parseArgs(['--let-seen']), /drive/);
  assert.throws(() => parseArgs(['--test-site', 'http://127.0.0.1:9', 'https://www.instagram.com/']), /test site/);
  assert.throws(() => parseArgs(['--out', 'x']), /test-site/);
  assert.deepStrictEqual(parseArgs(['--drive', 'd', '--let-seen']), { drive: 'd', letSeen: true });
  assert.strictEqual(parseArgs(['--help']), null);
  assert.throws(() => parseArgs(['--let-likes', '2']), /drive/);
  assert.throws(() => parseArgs(['--let-share-sheet']), /drive/);
  for (const n of ['0', '21', '1.5', 'x']) assert.throws(() => parseArgs(['--drive', 'd', '--let-likes', n]), /1 to 20/);
  assert.deepStrictEqual(parseArgs(['--drive', 'd', '--let-likes', '3', '--let-share-sheet']), { drive: 'd', letLikes: 3, letShareSheet: true });
  assert.throws(() => parseArgs(['--dev-reload']), /drive/);
  assert.deepStrictEqual(parseArgs(['--drive', 'd', '--dev-reload']), { drive: 'd', devReload: true });
});

// A like as the current build sends it from the reels feed.
const LIKE_VARS = { input: { actor_id: '1', client_mutation_id: '1', container_module: 'clips_viewer_clips_tab', media_id: '3001', tracking_token: 'x' } };
const like = (name, { vars = LIKE_VARS, doc = '27182485238052618', headers = {}, body = name } = {}) => ({
  method: 'POST', url: 'https://www.instagram.com/api/graphql', type: 'XHR',
  headers: { 'X-FB-Friendly-Name': name, ...headers },
  postData: `av=1&fb_api_req_friendly_name=${body}&doc_id=${doc}&variables=${encodeURIComponent(JSON.stringify(vars))}`,
});

test('--let-likes lets out a media\'s like up to its count, and an unlike only of a like it let out', () => {
  const likes = new LikeGate(2);
  const at = req => decide(req, { likes });
  assert.ok(at(like('usePolarisLikeMediaXIGLikeMutation')).pass);
  assert.ok(at(like('usePolarisLikeMediaXIGUnlikeMutation', { doc: '1' })).pass, 'an unlike by the pattern');
  const again = at(like('usePolarisLikeMediaXIGUnlikeMutation', { doc: '1' }));
  assert.ok(!again.pass && again.class === 'like' && /not liked in this session/.test(again.why), 'a second unlike of it is held');
  assert.ok(at(like('PolarisAPILikePostMutation', { doc: '28051398997871885' })).pass, 'the post page\'s like');
  const third = at(like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { ...LIKE_VARS.input, media_id: '3002_9' } } }));
  assert.ok(!third.pass && third.class === 'like' && /spent/.test(third.why), 'a third like is held');
  const ofHeld = at(rest('https://www.instagram.com/api/v1/web/likes/3002/unlike/'));
  assert.ok(!ofHeld.pass && /not liked in this session/.test(ofHeld.why), 'the unlike of a held like is held');
  assert.ok(at(rest('https://www.instagram.com/api/v1/web/likes/3001/unlike/')).pass, 'the REST unlike of a GraphQL like (pk_owner against pk)');
  assert.ok(!at(like('PolarisAPIUnlikePostMutation', { doc: '29100661379564082' })).pass, 'and nothing more to take back');
  assert.ok(!at(rest('https://www.instagram.com/api/v1/web/likes/3001/like/')).pass, 'the REST like counts too');
  assert.deepStrictEqual([likes.liked, likes.unliked, likes.refused], [2, 2, 5]);
  // The owner's own like, made before: its unlike never goes, however often pressed.
  const owners = new LikeGate(20);
  for (const req of [like('usePolarisLikeMediaXIGUnlikeMutation', { doc: '1', vars: { input: { ...LIKE_VARS.input, media_id: '777' } } }),
    rest('https://www.instagram.com/api/v1/web/likes/777/unlike/'), rest('https://www.instagram.com/api/v1/web/likes/777_5/unlike/')]) {
    const verdict = decide(req, { likes: owners });
    assert.ok(!verdict.pass && verdict.class === 'like', `an unlike of a media never liked here went: ${req.url}`);
  }

  const fresh = () => ({ likes: new LikeGate(5) });
  // Names the opening refuses whatever their variables, and calls that name
  // a like and are not one.
  const refused = [
    like('PolarisCommentActionsLikeMutation', { vars: { input: { comment_id: '5', actor_id: '1' } }, doc: '27184292767848867' }),
    like('PolarisCommentActionsLikeMutation'),
    like('PolarisCommentActionsUnlikeMutation'),
    like('usePolarisLikeMediaXIGLikeCommentMutation'),
    like('usePolarisStoryUnlikeMediaMutation'),
    like('PolarisStoriesV3LikeMutation'),
    like('usePolarisSaveMediaSaveMutation'),
    like('usePolarisUnsaveMediaUnlikeMutation'),
    like('usePolarisFollowMutation'),
    like('usePolarisShareMediaUnlikeMutation'),
    like('IGDMessageReactionMutation'),
    like('usePolarisDirectUnlikeMessageMutation'),
    like('usePolarisCreateMediaRepostMutation'),
    like('usePolarisLikeMediaXIGLikeMutation', { body: 'usePolarisFollowMutation' }),
    like('usePolarisLikeMediaXIGLikeMutation', { body: '' }),
    { ...like('usePolarisLikeMediaXIGLikeMutation'), headers: {} },
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { media_id: '3001', comment_id: '5' } } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { media_id: '3001', reel_ids: ['1'] } } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { media_id: 'not a pk' } } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: {} } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { ...LIKE_VARS.input, inventory_source: 'x' } } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { ...LIKE_VARS, other: 1 } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { media_id: '3001' } }),
    like('usePolarisLikeMediaXIGLikeMutation', { vars: { input: { ...LIKE_VARS.input, actor_id: { id: '1' } } } }),
    like('usePolarisMediaUnlikeReplyMutation'),
    like('usePolarisCaptionUnlikeMediaMutation'),
    // Repeated keys, read by their first copy here and maybe by their last there.
    { ...like('usePolarisLikeMediaXIGLikeMutation'), postData: `${like('usePolarisLikeMediaXIGLikeMutation').postData}&doc_id=27030919246576984&variables=%7B%7D` },
    { ...like('usePolarisLikeMediaXIGLikeMutation'), postData: `${like('usePolarisLikeMediaXIGLikeMutation').postData}&fb_api_req_friendly_name=usePolarisFollowMutation` },
    { ...like('usePolarisLikeMediaXIGLikeMutation'), postData: like('usePolarisLikeMediaXIGLikeMutation').postData.replace(/doc_id=\d+/, 'query_id=27030919246576984') },
    { ...like('usePolarisLikeMediaXIGLikeMutation'), postData: `${like('usePolarisLikeMediaXIGLikeMutation').postData}&query_hash=1` },
    like('usePolarisLikeMediaXIGLikeMutation', { doc: 'abc' }),
    like('usePolarisLikeMediaXIGLikeMutation', { doc: '29100661379564082' }),
    like('usePolarisLikeMediaXIGLikeMutation', { doc: '27365486596441074' }),
    like('usePolarisLikeMediaXIGLikeMutation', { headers: { 'X-Root-Field-Name': 'xig_comment_like' } }),
    like('usePolarisLikeMediaXIGUnlikeMutation', { headers: { 'X-Root-Field-Name': 'xig_media_like' } }),
    rest('https://www.instagram.com/api/v1/web/comments/like/5/'),
    rest('https://www.instagram.com/web/likes/1/like/'),
    { ...rest('https://www.instagram.com/api/v1/web/likes/1/like/'), type: 'Ping' },
    gql('PolarisStoriesV3SeenMutation'),
    rest('https://www.instagram.com/api/v1/friendships/create/1/'),
  ];
  for (const req of refused) {
    const verdict = decide(req, fresh());
    assert.ok(!verdict.pass, `let out: ${req.url} ${req.headers['X-FB-Friendly-Name'] || ''} ${req.postData}`);
    assert.notStrictEqual(verdict.class, 'like', `${req.headers['X-FB-Friendly-Name'] || req.url} taken for a like`);
  }
  assert.ok(decide(like('usePolarisLikeMediaXIGLikeCommentMutation'), fresh()).likeShaped, 'a like-shaped call is marked');
  assert.ok(decide(like('usePolarisLikeMediaXIGLikeMutation'), fresh()).pass);
  assert.ok(likeOf(like('usePolarisLikeMediaXIGLikeMutation')), 'likeOf names it');
  // Without the flag nothing changes.
  for (const req of [like('usePolarisLikeMediaXIGLikeMutation'), like('usePolarisLikeMediaXIGUnlikeMutation'), rest('https://www.instagram.com/api/v1/web/likes/1/unlike/')]) {
    const verdict = decide(req);
    assert.ok(!verdict.pass && verdict.class !== 'like', `let out without --let-likes: ${req.url}`);
  }
});

test('a heart is clicked under --let-likes only when it is a media\'s, and every other refusal stands', () => {
  const likes = { likes: true };
  const heart = { role: 'button', words: 'Like', icon: 24 };
  assert.strictEqual(judgeClick([heart], SITE, likes), null);
  assert.strictEqual(judgeClick([{ ...heart, words: 'Unlike' }], SITE, likes), null);
  assert.strictEqual(judgeClick([{ ...heart, words: 'Me gusta | Me gusta' }], SITE, likes), null);
  assert.ok(judgeClick([heart], SITE), 'without the flag');
  assert.ok(judgeClick([{ ...heart, icon: 12 }], SITE, likes), 'a comment\'s heart');
  assert.ok(judgeClick([{ ...heart, icon: 0 }], SITE, likes), 'a text "Like"');
  assert.ok(judgeClick([heart, { role: 'button', words: 'author 2h | Like' }], SITE, likes), 'a row around it that says more');
  for (const words of ['Like comment', 'Follow', 'Save', 'Share', 'Send', 'Unfollow', 'Comment like', 'Like | Save']) {
    assert.ok(judgeClick([{ ...heart, words }], SITE, likes), `clicked under --let-likes: ${words}`);
  }
});

test('the share sheet opens only under its flag, and nothing in it is pressed', () => {
  const share = { role: 'button', words: 'Share', icon: 24 };
  assert.ok(judgeClick([share], SITE));
  assert.strictEqual(judgeClick([share], SITE, { shareSheet: true }), null);
  assert.strictEqual(judgeClick([{ ...share, words: 'Compartir' }], SITE, { shareSheet: true }), null);
  for (const words of ['Share', 'Send', 'Copy link', 'Share to story']) {
    assert.ok(judgeClick([{ role: 'button', words, inDialog: true }], SITE, { shareSheet: true, likes: true }), `in the sheet: ${words}`);
  }
});

test('a video\'s own controls, the feed\'s tabs and a seek bar are clicked; Ignore and Dismiss are not', () => {
  for (const words of ['Unmute', 'Mute', 'Audio is muted', 'Toggle audio', 'Silenciar', 'Activar sonido']) {
    assert.strictEqual(judgeClick([{ role: 'button', words, nearVideo: true }], SITE), null, words);
    if (!refusedName(words)) continue;
    assert.ok(judgeClick([{ role: 'button', words }], SITE), `${words} away from a video`);
    assert.ok(judgeClick([{ role: 'button', words, nearVideo: true, inDialog: true }], SITE), `${words} in a menu`);
  }
  for (const words of ['Activar el audio', 'Turn on sound', 'Silenciar audio', 'Mute audio']) {
    assert.strictEqual(judgeClick([{ role: 'button', words, nearVideo: true }], SITE), null, words);
    assert.ok(judgeClick([{ role: 'button', words }], SITE), `${words} away from a video`);
  }
  for (const words of ['Activar notificaciones', 'Turn on post notifications', 'Mute audio and Follow', 'Activar']) {
    assert.ok(judgeClick([{ role: 'button', words, nearVideo: true }], SITE), `beside a video: ${words}`);
  }
  assert.strictEqual(judgeClick([{ role: 'tab', words: 'Following' }], SITE), null);
  assert.strictEqual(judgeClick([{ role: 'menuitem', words: 'Following' }], SITE), null);
  assert.strictEqual(judgeClick([{ role: 'button', words: 'Siguiendo', inTabs: true }], SITE), null, 'in a tab list');
  // A bare button named Following is a person's, on home as anywhere.
  assert.ok(judgeClick([{ role: 'button', words: 'Following' }], SITE), 'a bare button');
  assert.ok(judgeClick([{ role: 'button', words: 'Following', inDialog: true }], SITE));
  assert.strictEqual(judgeClick([{ role: 'video', words: '' }], SITE), null);
  assert.strictEqual(judgeClick([{ role: 'slider', words: '' }], SITE), null);
  assert.strictEqual(judgeClick([{ role: 'video', words: '' }, { role: 'button', words: '', wrapsMedia: true }], SITE), null);
  assert.ok(judgeClick([{ role: 'button', words: '' }], SITE), 'an unnamed control that wraps no video');
  for (const name of ['Ignore', 'Dismiss', 'Ignorar', 'Descartar']) assert.ok(judgeClick([{ role: 'button', words: name }], SITE), name);
  assert.strictEqual(refusedName('Not now'), null);
});

// The names the reels page gave on 2026-11-22: an icon's aria-label beside
// its own <title>, run together.
test('a name said twice, label and title run together, is judged as said once', () => {
  const likes = { likes: true, shareSheet: true };
  assert.strictEqual(judgeClick([{ role: 'button', words: 'Me gusta Me gusta | Me gusta', icon: 24 }], SITE, likes), null, 'the heart');
  assert.strictEqual(judgeClick([{ role: 'button', words: 'Ya no me gusta Ya no me gusta', icon: 24 }], SITE, likes), null, 'the red heart');
  assert.strictEqual(judgeClick([{ role: 'button', words: 'Compartir Compartir | Compartir', icon: 24 }], SITE, likes), null, 'the share opener');
  assert.strictEqual(judgeClick([{ role: 'button', words: 'El audio está silenciado El audio está silenciado', nearVideo: true }], SITE), null, 'the sound button');
  assert.strictEqual(judgeClick([{ role: 'tab', words: 'Siguiendo Siguiendo' }], SITE), null, 'a feed tab');
  for (const words of ['Guardar Guardar', 'Republicar Republicar', 'Me gusta Me gusta', 'Seguir Seguir', 'Publicar Publicar', 'Post Post']) {
    assert.ok(judgeClick([{ role: 'button', words, icon: 24 }], SITE), `without its rule: ${words}`);
  }
  assert.ok(judgeClick([{ role: 'button', words: 'Me gusta Me gusta', icon: 12 }], SITE, likes), 'a comment\'s heart, doubled');
  assert.ok(judgeClick([{ role: 'button', words: 'Compartir Compartir', inDialog: true }], SITE, likes), 'in a sheet, doubled');
  assert.strictEqual(refusedName('Publicar Publicar'), 'publicar');
  for (const words of ['1 mill.', '30,1 mil', 'Comentar Comentar']) assert.strictEqual(judgeClick([{ role: 'button', words }], SITE), null, words);
});

test('a player control in an unnamed wrapper is clicked; another named control in one is not', () => {
  const sound = { role: 'button', words: 'El audio está silenciado', nearVideo: true };
  const wrapper = { role: 'button', words: '' };
  assert.strictEqual(judgeClick([sound, wrapper], SITE), null);
  assert.strictEqual(judgeClick([{ role: 'button', words: 'Ajustar el volumen | El audio está silenciado', nearVideo: true }], SITE), null, 'the volume wrapper itself');
  assert.strictEqual(judgeClick([{ role: 'slider', words: 'Ajustar el volumen' }, wrapper], SITE), null, 'the volume slider in it');
  assert.ok(judgeClick([{ ...sound, nearVideo: false }, wrapper], SITE), 'away from a video');
  assert.ok(judgeClick([{ role: 'button', words: 'Next' }, wrapper], SITE), 'a named control that is no player\'s');
  assert.ok(judgeClick([sound, { role: 'button', words: 'Seguir' }], SITE), 'a named control around it is judged');
});

test('a video under layers is clicked through unnamed ones, and never through a refused control or link', () => {
  const video = { role: 'video', name: 'video 1.0 of 3.0 s, playing', words: '' };
  const layer = { role: 'button', name: '', words: '', wrapsMedia: true };
  const at = over => ({ target: video, chain: [video, layer], over });
  const opts = { likes: true };
  assert.strictEqual(judgePoint(at([layer, { text: true, role: 'text', name: 'a reel to watch', words: 'a reel to watch' }]), 'click', SITE), null);
  assert.strictEqual(judgePoint(at([layer]), 'dblclick', SITE, opts), null);
  assert.strictEqual(judgePoint(at([{ role: 'button', name: 'Pausar', words: 'Pausar', nearVideo: true }]), 'click', SITE), null, 'a play button over it');
  assert.strictEqual(judgePoint(at([{ role: 'link', isLink: true, href: 'https://www.instagram.com/reels/x/', name: '', words: '' }]), 'click', SITE), null);
  assert.match(judgePoint(at([{ role: 'button', name: 'Seguir', words: 'Seguir' }]), 'click', SITE), /over button "Seguir".*seguir/);
  assert.match(judgePoint(at([{ role: 'link', isLink: true, href: 'https://www.instagram.com/direct/t/1/', name: '', words: '' }]), 'dblclick', SITE, opts), /direct/);
  assert.match(judgePoint(at([{ role: 'button', name: 'Me gusta', words: 'Me gusta', icon: 12 }]), 'dblclick', SITE, opts), /me gusta/);
  assert.match(judgePoint({ target: video, chain: [video, { role: 'button', words: 'Follow' }], over: [] }, 'click', SITE), /follow/, 'a named control around it');
  assert.strictEqual(judgePoint(at([{ role: 'button', name: 'Seguir', words: 'Seguir' }]), 'wheel', SITE), null, 'a wheel presses nothing');
});

// What the review of 2026-11-22 found pressed through a video: an unnamed
// icon over it, a row of a sheet, a text a page handles a click on.
test('through a video, nothing is pressed that a click on it alone would refuse', () => {
  const video = { role: 'video', name: 'video 1.0 of 3.0 s, playing', words: '' };
  const point = (over, chain = [video]) => ({ target: video, chain, over });
  const icon = { role: 'button', name: '', words: '', icon: 24 };
  assert.match(judgePoint(point([icon]), 'click', SITE), /over button "": nothing says what it does/, 'an unnamed icon over it');
  assert.match(judgePoint(point([], [video, icon]), 'click', SITE), /nothing says what it does/, 'an unnamed control the point is in');
  assert.strictEqual(judgePoint(point([{ ...icon, wrapsMedia: true }], [video, { ...icon, wrapsMedia: true }]), 'click', SITE), null, 'the player\'s layer');
  assert.match(judgePoint(point([{ role: 'button', name: 'friend_1 Enviar', words: 'friend_1 Enviar | Enviar' }]), 'click', SITE), /enviar/, 'a sheet\'s row');
  assert.match(judgePoint(point([{ text: true, role: 'text', name: 'Seguir', words: 'Seguir' }]), 'click', SITE), /over text "Seguir".*seguir/, 'a text that says follow');
  assert.match(judgePoint(point([{ text: true, role: 'text', name: 'a caption that says like', words: 'a caption that says like' }]), 'dblclick', SITE, { likes: true }), /like/);
  // An unnamed wrapper still passes around what a rule allowed.
  const sound = { role: 'button', words: 'El audio está silenciado', nearVideo: true };
  assert.strictEqual(judgeClick([sound, { role: 'button', words: '' }], SITE), null);
});

test('Enter and Space are judged by what they would press', () => {
  const opts = { likes: true };
  for (const f of [{ kind: 'page' }, { kind: 'text', name: 'author and caption' }, { kind: 'video', target: { role: 'video', name: 'v' } }]) {
    assert.strictEqual(judgeKey('Space', f, SITE), null, f.kind);
    assert.strictEqual(judgeKey('Enter', f, SITE), null, f.kind);
  }
  const control = (role, words, more = {}) => ({ kind: 'control', target: { role, name: words }, chain: [{ role, words, ...more }], ...more });
  assert.strictEqual(judgeKey('Space', control('button', 'Me gusta', { icon: 24 }), SITE, opts), null, 'a heart under --let-likes');
  assert.match(judgeKey('Space', control('button', 'Me gusta', { icon: 24 }), SITE), /would press button "Me gusta"/);
  assert.match(judgeKey('Space', control('button', 'Seguir'), SITE, opts), /seguir/);
  assert.match(judgeKey('Space', control('textbox', 'Search', { search: true }), SITE), /types a space/);
  assert.strictEqual(judgeKey('Enter', control('textbox', 'Search', { search: true }), SITE), null);
  assert.match(judgeKey('Enter', control('textbox', 'Add a comment'), SITE), /not a search field/);
  assert.match(judgeKey('Enter', { ...control('textbox', 'Search', { search: true }), dialogWords: 'Share | Send' }, SITE), /send/);
  assert.match(judgeKey('Enter', { kind: 'frame', name: 'x' }, SITE), /frame/);
  assert.match(judgeKey('Space', null, SITE), /cannot be read/);
  assert.strictEqual(judgeKey('ArrowDown', control('button', 'Seguir'), SITE), null, 'an arrow presses nothing');
  // Text a script focused is judged by its words; anything Tab reaches, as
  // a control; a contenteditable field, as a field (the page side says so).
  assert.match(judgeKey('Space', { kind: 'text', name: 'Seguir', words: 'Seguir' }, SITE), /words say "seguir"/);
  assert.strictEqual(judgeKey('Space', { kind: 'text', name: 'author_es a reel', words: 'author_es a reel' }, SITE), null);
  for (const key of ['Enter', 'Space']) {
    assert.match(judgeKey(key, control('focusable', 'Seguir'), SITE), /seguir/, `${key} on a focusable "Seguir"`);
    assert.match(judgeKey(key, control('focusable', ''), SITE), /nothing says what it does/, `${key} on an unnamed focusable`);
    assert.ok(judgeKey(key, control('textbox', 'Add a comment'), SITE), `${key} in a comment field`);
  }
});

test('--dev-reload reads the rules again, keeps the last good ones, and never the net', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'snob-reload-'));
  for (const f of ['net.js', 'clicks.js', 'driving.js']) fs.copyFileSync(path.join(__dirname, f), path.join(dir, f));
  const edit = (f, from, to) => {
    const text = fs.readFileSync(path.join(dir, f), 'utf8');
    assert.ok(text.includes(from), `${from} not in ${f}`);
    fs.writeFileSync(path.join(dir, f), text.replace(from, to));
  };
  const rules = new Rules({ reload: true, dir });
  const net = require(path.join(dir, 'net.js'));
  assert.deepStrictEqual(rules.refresh(), { said: [], changed: false }, 'nothing changed, nothing said');
  assert.strictEqual(rules.clicks.refusedName('Comentar'), null);
  const first = rules.version;

  edit('clicks.js', "'ignore', 'dismiss',\n", "'ignore', 'dismiss', 'comentar',\n");
  let r = rules.refresh();
  assert.ok(r.changed && /clicks\.js read again/.test(r.said.join()), r.said.join());
  assert.strictEqual(rules.clicks.refusedName('Comentar'), 'comentar');
  assert.notStrictEqual(rules.version, first);
  assert.deepStrictEqual(rules.refresh().said, [], 'said once');

  const good = fs.readFileSync(path.join(dir, 'clicks.js'), 'utf8');
  fs.writeFileSync(path.join(dir, 'clicks.js'), `${good}\nthis is not ( javascript`);
  r = rules.refresh();
  assert.ok(!r.changed && /clicks\.js on disk was NOT taken/.test(r.said.join()), r.said.join());
  assert.strictEqual(rules.clicks.refusedName('Comentar'), 'comentar', 'the last good rules stay');
  assert.ok(/NOT taken/.test(rules.refresh().said.join()), 'and it is said until fixed');

  fs.writeFileSync(path.join(dir, 'clicks.js'), good.replace('function judgeClick(chain, site = siteOf(), opts = {}) {', 'function judgeClick() { return null;'));
  r = rules.refresh();
  assert.ok(/NOT taken \(it does not keep the floor: it lets a click on button "Follow"/.test(r.said.join()), r.said.join());
  assert.ok(rules.clicks.judgeClick([{ role: 'button', words: 'Follow' }], SITE), 'a floor breaker is never taken');

  edit('driving.js', 'const videoName = v => `video ${', 'const videoName = v => `clip ${');
  r = rules.refresh();
  assert.ok(/the page side of driving\.js read again/.test(r.said.join()) && /`clip \$\{/.test(String(rules.pageSide)), r.said.join());
  const sideAt = rules.version;
  edit('driving.js', "if (op === 'state') return state();", "if (op === 'state' return state();");
  assert.ok(/driving\.js on disk was NOT taken/.test(rules.refresh().said.join()));
  assert.ok(/`clip \$\{/.test(String(rules.pageSide)), 'the last good page side stays');
  edit('driving.js', "if (op === 'state' return state();", "if (op === 'state') return state();");
  // An edit outside the page side is never run: it is said, and the
  // version stays.
  edit('driving.js', "const KEYS = new Set(['Escape',", "const KEYS = new Set(['Tab', 'Escape',");
  r = rules.refresh();
  assert.deepStrictEqual(r.said.filter(l => /driving\.js/.test(l)), ['dev reload: driving.js changed outside the page side: not applied (restart the recorder)']);
  assert.strictEqual(r.changed, false);
  assert.strictEqual(rules.version, sideAt);
  fs.writeFileSync(path.join(dir, 'driving.js'), `${fs.readFileSync(path.join(dir, 'driving.js'), 'utf8')}\n}}}`);
  assert.ok(/not applied/.test(rules.refresh().said.join()), 'nor is a broken file outside it run');

  // The net on disk says pass everything; what the rules see of it, and
  // what decides, is the module loaded first.
  edit('net.js', 'function decide(req, {', "function decide() { return { pass: true, class: 'read', why: 'edited' }; }\nfunction decideWas(req, {");
  fs.writeFileSync(path.join(dir, 'clicks.js'), `${good}\n// read once more\n`);
  r = rules.refresh();
  assert.ok(r.changed && /clicks\.js read again/.test(r.said.join()), r.said.join());
  assert.strictEqual(require(path.join(dir, 'net.js')), net);
  assert.ok(!net.decide(gql('usePolarisFollowMutation')).pass, 'the net is the one the process started with');
  assert.ok(Object.isFrozen(net), 'and frozen');
  assert.strictEqual(floorBreak(require('./clicks')), null);
  assert.match(floorBreak({ ...require('./clicks'), judgeKey: () => null }), /lets Enter/);

  // A reloaded clicks.js runs with builtins of its own: one that patches
  // them changes nothing of what decides, and it requires ./net alone.
  const follow = gql('usePolarisFollowMutation');
  fs.writeFileSync(path.join(dir, 'clicks.js'), good.replace("'use strict';",
    "'use strict';\n{ const has = Set.prototype.has; Set.prototype.has = function (v) { return (typeof v === 'string' && /Mutation$/.test(v)) || has.call(this, v); }; }"));
  r = rules.refresh();
  assert.ok(r.changed && /clicks\.js read again/.test(r.said.join()), r.said.join());
  assert.ok(!net.decide(follow).pass && !require('./net').decide(follow).pass, 'a patched builtin reaches no net');
  assert.ok(rules.clicks.judgeClick([{ role: 'button', words: 'Follow' }], SITE), 'and the rules still judge');
  fs.writeFileSync(path.join(dir, 'clicks.js'), good.replace("'use strict';", "'use strict';\nrequire('fs');"));
  assert.match(rules.refresh().said.join(), /NOT taken \(clicks\.js may require \.\/net alone/);
  fs.writeFileSync(path.join(dir, 'clicks.js'), good.replace("'use strict';", "'use strict';\nfor (;;) {}"));
  assert.match(rules.refresh().said.join(), /NOT taken \(Script execution timed out/);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('the play reports are let through, by a decision the recording names', () => {
  assert.strictEqual(PLAY_REPORTS, true);
  const cvc = rest('https://www.instagram.com/video/unified_cvc/');
  const verdict = decide(cvc);
  assert.ok(verdict.pass && /PLAY_REPORTS/.test(verdict.why));
  assert.ok(decide(cvc, { likes: new LikeGate(1) }).pass);
  const held = decide(cvc, { playReports: false });
  assert.ok(!held.pass && held.class === 'seen');
  const said = describePlayReports();
  assert.ok(said.letThrough && /unified_cvc/.test(said.viewCount) && /websocket/.test(said.realtime));
});

test('a redacted value leaves a salted hash, the same for the same value wherever it is', () => {
  const T1 = 'AQxT1-tracking/token+value=1234567890';
  const T2 = 'AQxT2-another/token+value=0987654321';
  useSalt(Buffer.alloc(32, 7));
  const events = () => [
    clean({ kind: 'api', url: 'https://www.instagram.com/api/graphql', postData: `variables=${encodeURIComponent(JSON.stringify({ tracking_token: T1 }))}`,
      body: JSON.stringify({ data: { a: { organic_tracking_token: T1 }, b: { tracking_token: T2 } } }) }),
    clean({ kind: 'nav', url: `https://www.instagram.com/reels/?tracking_token=${encodeURIComponent(T1)}&x=1` }),
  ];
  const hashes = written => [...written.matchAll(/h=([0-9a-f]{10})/g)].map(m => m[1]);
  const [api, nav] = events();
  const inForm = hashes(decodeURIComponent(api.postData))[0];
  const body = JSON.parse(api.body).data;
  const inBody = hashes(body.a.organic_tracking_token)[0];
  const other = hashes(body.b.tracking_token)[0];
  const inUrl = hashes(nav.url)[0];
  assert.ok(inForm && inForm === inBody && inBody === inUrl, `${inForm} ${inBody} ${inUrl}`);
  assert.notStrictEqual(inBody, other);
  const all = JSON.stringify([api, nav]);
  for (const t of [T1, T2, encodeURIComponent(T1)]) assert.ok(!all.includes(t), 'a token left in');
  assert.match(body.a.organic_tracking_token, /^<redacted:\d+:h=[0-9a-f]{10}>$/);
  // By value too: a secret learned and met again is hashed as itself.
  learn('csrftoken', 'Zq9-learned-secret-value-1');
  const known = scrubKnown(`a ${encodeURIComponent('Zq9-learned-secret-value-1')} b Zq9-learned-secret-value-1`);
  const [k1, k2] = hashes(known);
  assert.ok(k1 && k1 === k2 && !known.includes('learned-secret'), known);
  // The header's cookies keep their names.
  const cookies = redactHeaders({ Cookie: 'csrftoken=abc123def456; ds_user_id=42' }).Cookie;
  assert.match(cookies, /^csrftoken=<redacted:12:h=[0-9a-f]{10}>; ds_user_id=<redacted:2:h=[0-9a-f]{10}>$/);
  // Another salt, other hashes.
  useSalt(Buffer.alloc(32, 8));
  assert.notStrictEqual(hashes(JSON.parse(events()[0].body).data.a.organic_tracking_token)[0], inBody);
});

test('a value never compared leaves no hash: a password, its envelope, a two-factor code, a login\'s values', () => {
  useSalt(Buffer.alloc(32, 9));
  const login = clean({ kind: 'api', url: 'https://www.instagram.com/api/v1/web/accounts/login/ajax/',
    requestHeaders: {}, postData: 'enc_password=%23PWD_INSTAGRAM_BROWSER%3A10%3A1763800000%3AQUJDREVGRw%3D%3D&username=someone%40example.org&optIntoOneTap=false',
    body: '{"user":true,"authenticated":true}' });
  const twoFactor = clean({ kind: 'req', url: 'https://www.instagram.com/api/graphql', method: 'POST',
    postData: `fb_api_req_friendly_name=useCAAFetchTwoFactorMutation&doc_id=1&variables=${encodeURIComponent(JSON.stringify({ verificationCode: '482913', two_factor_identifier: 'abcdefgh1234' }))}` });
  const free = clean({ kind: 'api', url: 'https://www.instagram.com/ajax/bz', postData: 'q=1',
    body: 'x {"x":"#PWD_INSTAGRAM_BROWSER:0:1763800000:hunter2pass"} and {"password":"hunter2pass"} and {\\"verification_code\\":\\"482913\\"}' });
  const form = clean({ kind: 'req', url: 'https://www.instagram.com/ajax/x/', method: 'POST', postData: 'password=hunter2pass&verificationCode=482913&fb_dtsg=Zq9AbCdEfGhIjKlMn' });
  const all = JSON.stringify([login, twoFactor, free, form]);
  for (const secret of ['hunter2pass', '482913', 'someone', 'QUJDREVGRw', 'abcdefgh1234', '1763800000:hunter']) {
    assert.ok(!all.includes(secret), `${secret} left in ${all}`);
  }
  const decoded = s => decodeURIComponent(String(s).replace(/\+/g, ' '));
  for (const [what, text] of [['login', decoded(login.postData)], ['two-factor', decoded(twoFactor.postData)], ['free text', free.body]]) {
    assert.ok(!/h=[0-9a-f]{10}/.test(text), `${what} keeps a hash: ${text}`);
  }
  assert.match(free.body, /<redacted:pwd>/);
  assert.match(decoded(form.postData), /password=<redacted:11>&verificationCode=<redacted:6>&fb_dtsg=<redacted:17:h=[0-9a-f]{10}>/, 'a token is still hashed');
});

test('a key the person types is told by count and time only: AltGr, emoji and password fields included, and Space on the page is a key', async () => {
  const { USER_SCRIPT } = require('./record');
  const sent = [];
  const on = {};
  const ctx = {
    addEventListener: (type, f) => { (on[type] = on[type] || []).push(f); },
    document: { addEventListener() {}, visibilityState: 'visible' },
    location: { origin: 'https://www.instagram.com', pathname: '/', href: 'https://www.instagram.com/' },
    setTimeout, clearTimeout,
    __snobRecord: s => sent.push(JSON.parse(s)),
  };
  ctx.window = ctx;
  ctx.top = ctx;
  require('vm').runInNewContext(USER_SCRIPT, ctx);
  const press = (key, target, mods = {}) => on.keydown.forEach(f => f({
    key, target, ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, ...mods,
    getModifierState: m => m === 'AltGraph' && !!mods.altGr,
  }));
  const field = (type, autocomplete = '') => ({ tagName: 'INPUT', type, isContentEditable: false, getAttribute: n => (n === 'autocomplete' ? autocomplete : null) });
  const email = field('text');
  const body = { tagName: 'BODY', isContentEditable: false, getAttribute: () => null };
  const settle = () => new Promise(resolve => setTimeout(resolve, 900));
  for (const k of 'me') press(k, email);
  press('AltGraph', email, { ctrlKey: true, altKey: true });
  press('@', email, { ctrlKey: true, altKey: true, altGr: true });
  press('€', email, { ctrlKey: true, altKey: true });
  press('😀', email);
  press('Shift', email, { shiftKey: true });
  press(' ', email);
  await settle();
  for (const target of [field('password'), field('text', 'one-time-code')]) {
    for (const k of ['h', 'Backspace', '!', '7']) press(k, target);
    press('Enter', target);
    await settle();
  }
  press(' ', body);
  press('c', body, { ctrlKey: true });
  const all = JSON.stringify(sent);
  for (const leak of ['"@"', '€', '😀', '"h"', '"!"', '"7"', 'Backspace', 'AltGraph', 'Shift"']) assert.ok(!all.includes(leak), `${leak} in ${all}`);
  const typed = sent.filter(e => e.ev === 'typed');
  assert.deepStrictEqual(typed.map(e => e.chars === undefined ? e.field : e.chars), [6, 'secret', 'secret'], all);
  assert.ok(typed.slice(1).every(e => Object.keys(e).join() === 'ev,field'), 'a secret field says nothing but that');
  assert.deepStrictEqual(sent.filter(e => e.ev === 'key').map(e => e.key), ['Enter', 'Enter', 'Space', 'c'], all);
});

test('the realtime socket\'s claims never reach the file', () => {
  const claim = 'hmac_ttl.1763760000.AbCdEfGhIjKlMnOpQrStUvWxYz012345';
  const other = 'not-an-hmac-but-a-claim-0123456789';
  for (const body of [JSON.stringify({ identity: { appScopedIdentity: { claims: [claim, other] } } }),
    `{"identity":{"appScopedIdentity":{"claims":["${other}","${claim}`]) {
    const written = JSON.stringify(clean({ kind: 'ws', ev: 'sent', body }));
    assert.ok(!written.includes(claim.slice(-20)) && !written.includes(other.slice(0, 12)), written);
  }
});

test('one record is one line, whatever its strings hold', () => {
  const breaks = [String.fromCharCode(0x2028), String.fromCharCode(0x2029), String.fromCharCode(0x85), '\n', '\r', '\r\n'];
  const event = { kind: 'api', body: JSON.stringify({ caption: `a${breaks.join('b')}c` }), note: `x${breaks.join('')}y` };
  const line = jsonLine(clean(event));
  // As a reader that ends a line at any of Unicode's line breaks would split it.
  const splitter = new RegExp(`\\r\\n|[\\n\\r\\v\\f\\x1c-\\x1e${String.fromCharCode(0x85, 0x2028, 0x2029)}]`);
  assert.strictEqual(line.split(splitter).length, 1, 'split into several lines');
  assert.deepStrictEqual(JSON.parse(line), clean(event));
  assert.strictEqual(JSON.parse(JSON.parse(line).body).caption, `a${breaks.join('b')}c`);
});

test('summarize.js skips a broken line, and labels an operation from every call, on every GraphQL address', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'snob-summarize-'));
  const file = path.join(dir, 'events.jsonl');
  const api = (name, path, form) => jsonLine({ kind: 'api', url: `https://www.instagram.com${path}`, method: 'POST', status: 200,
    requestHeaders: { 'x-fb-friendly-name': name }, postData: `fb_api_req_friendly_name=${name}&doc_id=7&${form}`, body: '{"data":{"x":1}}' });
  fs.writeFileSync(file, [
    jsonLine({ kind: 'start' }),
    api('FeedQuery', '/graphql/query', 'variables=%7B%7D'),
    '{"kind":"api","body":"the first half of a record',
    'and the rest of it"}',
    api('FeedQuery', '/graphql/query', `variables=${encodeURIComponent('{"feed_view_info":[]}')}`),
    api('PolarisStoriesV3AdsPoolQuery', '/ads/igwww_ads_graphql/', `variables=${encodeURIComponent('{"tray_user_ids":[]}')}`),
  ].join('\n') + '\n');
  const run = mode => execFileSync(process.execPath, [path.join(__dirname, 'summarize.js'), ...mode, '--from', file],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  const said = execFileSync(process.execPath, ['-e', `
    const { spawnSync } = require('child_process');
    const r = spawnSync(process.execPath, [${JSON.stringify(path.join(__dirname, 'summarize.js'))}, 'ops', '--from', ${JSON.stringify(file)}], { encoding: 'utf8' });
    process.stdout.write(JSON.stringify({ out: r.stdout, err: r.stderr, status: r.status }));`], { encoding: 'utf8' });
  const { out, err, status } = JSON.parse(said);
  assert.strictEqual(status, 0, err);
  assert.match(err, /skipped 2 broken lines/);
  assert.match(out, /FeedQuery .*carries:feed_view_info/);
  assert.match(out, /\/ads\/igwww_ads_graphql\/ PolarisStoriesV3AdsPoolQuery .*carries:tray_user_ids/);
  assert.match(run([]), /api endpoints/);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('summarize.js plays puts a video\'s own events beside its play reports and the likes', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'snob-plays-'));
  const file = path.join(dir, 'events.jsonl');
  const t = s => `2026-11-22T12:00:${String(s).padStart(2, '0')}.000Z`;
  fs.writeFileSync(file, [
    { kind: 'mark', seq: 1, t: t(0), n: 1, note: 'one long play', by: 'agent' },
    { kind: 'video', seq: 2, t: t(1), el: 1, frame: 'top', ev: 'play', at: 0, duration: 12.5, paused: false, muted: true, loop: true, rate: 1 },
    { kind: 'req', seq: 3, t: t(2), rid: 7, method: 'POST', url: 'https://www.instagram.com/video/unified_cvc/', postData: 'd=1&pf=2&sa=3' },
    { kind: 'api', seq: 4, t: t(2), rid: 7, method: 'POST', url: 'https://www.instagram.com/video/unified_cvc/', status: 200 },
    { kind: 'video', seq: 5, t: t(14), el: 1, frame: 'top', ev: 'looped', at: 0.1, duration: 12.5, paused: false, muted: true, loop: true, rate: 1, from: 12.4 },
    { kind: 'like', seq: 6, t: t(15), dir: 'like', media: '3001', verdict: 'let', name: 'usePolarisLikeMediaXIGLikeMutation' },
    { kind: 'api', seq: 7, t: t(16), rid: 8, method: 'POST', url: 'https://www.instagram.com/api/graphql', status: 200 },
  ].map(jsonLine).join('\n') + '\n');
  const out = execFileSync(process.execPath, [path.join(__dirname, 'summarize.js'), 'plays', '--from', file], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  fs.rmSync(dir, { recursive: true, force: true });
  const said = out.split('\n').filter(Boolean);
  assert.match(said[0], /#1 \(agent\) one long play/);
  assert.match(said[1], /video {2}el 1 play .*0 of 12.5 s {2}playing muted loop/);
  assert.match(said[2], /report left {2}rid 7 {2}keys d,pf,sa/);
  assert.match(said[3], /report 200 {2}rid 7/);
  assert.match(said[4], /looped .* from 12.4/);
  assert.match(said[5], /like {3}media 3001 {2}let through/);
  assert.strictEqual(said.length, 6, 'a GraphQL read is not a play');
});

test('no write or seen call in the recordings would get past the net', t => {
  const out = path.join(__dirname, 'out');
  const runs = fs.existsSync(out) ? fs.readdirSync(out).filter(r => fs.existsSync(path.join(out, r, 'events.jsonl'))) : [];
  if (!runs.length) return t.skip('no recordings under out/');
  const passedMutations = new Set();
  // And under --let-likes, what gets out that is neither a read nor telemetry.
  const passedUnderLikes = new Set();
  let requests = 0;
  let likesLet = 0;
  for (const run of runs) {
    const likes = new LikeGate(20);
    for (const line of lines(path.join(out, run, 'events.jsonl'))) {
      if (!line.startsWith('{"kind":"req"')) continue;
      let e;
      try { e = JSON.parse(line); } catch { continue; }
      requests++;
      const name = e.friendly || /(?:^|&)fb_api_req_friendly_name=([^&]*)/.exec(e.postData || '')?.[1] || '';
      const req = { method: e.method, url: e.url, headers: name ? { 'x-fb-friendly-name': name } : {}, postData: e.postData, type: e.type };
      const verdict = decide(req);
      if (verdict.pass && (/Mutation/.test(name) || /seen/i.test(new URL(e.url).pathname) && !/unified_cvc/.test(e.url))) {
        passedMutations.add(`${name} ${new URL(e.url).pathname}`);
      }
      const opened = decide(req, { likes });
      if (opened.pass && opened.class !== 'read' && opened.class !== 'telemetry') {
        if (opened.class === 'like' && /^(use)?Polaris\w*(Like|Unlike)\w*Mutation$/.test(name) && !/Comment/.test(name)) likesLet++;
        else passedUnderLikes.add(`${opened.class} ${name} ${new URL(e.url).pathname}`);
      }
    }
  }
  assert.ok(requests > 0);
  assert.deepStrictEqual([...passedMutations], []);
  assert.deepStrictEqual([...passedUnderLikes], []);
  assert.ok(likesLet > 0, 'the recorded likes are known to the opening');
});
