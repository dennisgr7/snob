import { SITE } from '@/lib/site';
import { VERSION } from '@/lib/version';

type Node = Record<string, unknown>;

const websiteId = `${SITE.url}/#website`;
const softwareId = `${SITE.url}/#software`;

function baseNodes(): Node[] {
  return [
    {
      '@type': 'WebSite',
      '@id': websiteId,
      url: `${SITE.url}/`,
      name: SITE.name,
      description: SITE.description,
      inLanguage: SITE.locale,
      about: { '@id': softwareId },
    },
    {
      '@type': 'SoftwareApplication',
      '@id': softwareId,
      name: SITE.name,
      alternateName: SITE.category,
      description: SITE.description,
      applicationCategory: 'UtilitiesApplication',
      operatingSystem: 'Windows 11, macOS, Linux',
      processorRequirement: 'x86_64 or ARM64; Apple Silicon on macOS',
      softwareVersion: VERSION,
      url: `${SITE.url}/`,
      downloadUrl: `${SITE.repository}/releases/latest`,
      codeRepository: SITE.repository,
      license: SITE.license,
      isAccessibleForFree: true,
      offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
    },
  ];
}

export function jsonLd(pageUrl: URL, extra: Node[] = []): string {
  const graph = {
    '@context': 'https://schema.org',
    '@graph': [
      ...baseNodes(),
      {
        '@type': 'WebPage',
        '@id': pageUrl.href,
        url: pageUrl.href,
        isPartOf: { '@id': websiteId },
        inLanguage: SITE.locale,
      },
      ...extra,
    ],
  };
  return JSON.stringify(graph).replaceAll('<', '\u003c');
}
