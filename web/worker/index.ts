interface Env {
  ASSETS: { fetch(request: Request): Promise<Response> };
}

const RANGE = /^bytes=(\d*)-(\d*)$/;

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method !== 'GET' && request.method !== 'HEAD') {
      return new Response(null, { status: 405, headers: { Allow: 'GET, HEAD' } });
    }
    const asset = await env.ASSETS.fetch(new Request(request.url));
    if (!asset.ok) return asset;

    const headers = new Headers({
      'Content-Type': asset.headers.get('Content-Type') ?? 'application/octet-stream',
      'Accept-Ranges': 'bytes',
      'Cache-Control': 'public, max-age=0, must-revalidate',
      'X-Content-Type-Options': 'nosniff',
    });
    const etag = asset.headers.get('ETag');
    if (etag) {
      headers.set('ETag', etag);
      if (request.headers.get('If-None-Match') === etag) return new Response(null, { status: 304, headers });
    }

    const body = await asset.arrayBuffer();
    const size = body.byteLength;
    const range = RANGE.exec(request.headers.get('Range') ?? '');
    const [, first = '', last = ''] = range ?? [];
    if (!range || (first === '' && last === '')) return new Response(body, { headers });

    const start = first === '' ? Math.max(0, size - Number(last)) : Number(first);
    const end = first !== '' && last !== '' ? Math.min(Number(last), size - 1) : size - 1;
    if (start >= size || start > end) {
      headers.set('Content-Range', `bytes */${size}`);
      return new Response(null, { status: 416, headers });
    }
    headers.set('Content-Range', `bytes ${start}-${end}/${size}`);
    return new Response(body.slice(start, end + 1), { status: 206, headers });
  },
};
