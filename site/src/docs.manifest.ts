export interface DocEntryMeta {
  slug: string;
  sourceFile: string;
  section: 'Start Here' | 'Security & Networking' | 'Platforms & Maintenance';
  title: string;
  navTitle: string;
  description: string;
}

export interface ExternalDocLink {
  title: string;
  description: string;
  sourceFile: string;
}

export const DOC_SECTIONS: DocEntryMeta['section'][] = [
  'Start Here',
  'Security & Networking',
  'Platforms & Maintenance',
];

export const USER_DOCS: DocEntryMeta[] = [
  {
    slug: 'getting-started',
    sourceFile: 'getting-started.md',
    section: 'Start Here',
    title: 'Getting Started',
    navTitle: 'Getting Started',
    description:
      'Install Domovoi on macOS, Windows, Linux, iOS, or Android, start your local server, and pair your first remote device over iroh.',
  },
  {
    slug: 'features',
    sourceFile: 'features.md',
    section: 'Start Here',
    title: 'Features & Workflows',
    navTitle: 'Features & Workflows',
    description:
      'Multi-agent control, Claude Code and Codex session sync, inline diffs, checkpoints, persistent terminals, artifacts, web preview, webhooks, and MCP orchestration.',
  },
  {
    slug: 'security-and-privacy',
    sourceFile: 'security-and-privacy.md',
    section: 'Security & Networking',
    title: 'Security, Privacy & Iroh',
    navTitle: 'Security, Privacy & Iroh',
    description:
      'Zero data collection (not even optional), dial-by-key QUIC over iroh, device-bound sessions, same-machine mutual-proof auth, and host hardening.',
  },
  {
    slug: 'remote-access',
    sourceFile: 'remote-access.md',
    section: 'Security & Networking',
    title: 'Remote Access, Pairing & Push',
    navTitle: 'Remote Access & Push',
    description:
      'Enable iroh remote access, configure custom relays or LAN-only mode, pair devices with QR codes, set up BYO APNs or UnifiedPush, and run headless Linux services.',
  },
  {
    slug: 'configuration',
    sourceFile: 'configuration.md',
    section: 'Security & Networking',
    title: 'Configuring the Server',
    navTitle: 'Server Configuration',
    description:
      'Every settings file, command-line flag, and environment variable of Domovoi Server, which one wins, and how to turn a provider off or stop importing its terminal sessions.',
  },
  {
    slug: 'platforms',
    sourceFile: 'platforms.md',
    section: 'Platforms & Maintenance',
    title: 'Native Apps & Platform Guides',
    navTitle: 'Native Apps & Platforms',
    description:
      'Native clients across macOS, iOS, iPadOS, Windows, Linux, and Android (SwiftUI, Jetpack Compose, and Domovoi Raven) sharing one Rust Crux core with CI-enforced parity.',
  },
  {
    slug: 'windows',
    sourceFile: 'windows.md',
    section: 'Platforms & Maintenance',
    title: 'Windows Guide',
    navTitle: 'Windows Guide',
    description:
      'Per-user MSI installers with no admin privileges, Domovoi Raven desktop app (Vulkan), hidden server launcher, Windows Scheduled Task service, and known limits.',
  },
  {
    slug: 'upgrading',
    sourceFile: 'upgrading.md',
    section: 'Platforms & Maintenance',
    title: 'Upgrading to Domovoi',
    navTitle: 'Upgrading',
    description:
      'Protocol version 4 migration, automatic SQLite backup and compaction, renamed MCP tools and environment variables, and removed legacy endpoints.',
  },
];

export const CONTRIBUTOR_DOCS: ExternalDocLink[] = [
  {
    title: 'Development Guide',
    description: 'Architecture, repository layout, build prerequisites, and packaging.',
    sourceFile: 'development.md',
  },
  {
    title: 'Verification & Tests',
    description: 'Automated server RPC suites, client replay, and parity enforcement.',
    sourceFile: 'verification.md',
  },
  {
    title: 'Performance Ledger',
    description: 'Benchmarks, binary size tracking, and measurement methodology.',
    sourceFile: 'performance.md',
  },
  {
    title: 'TestFlight Uploads',
    description: 'Archiving, signing, and publishing the iOS build to TestFlight.',
    sourceFile: 'testflight.md',
  },
];

export function getDocMeta(slug: string): DocEntryMeta | undefined {
  return USER_DOCS.find((doc) => doc.slug === slug);
}

export function getAdjacentDocs(slug: string): {
  prev?: DocEntryMeta;
  next?: DocEntryMeta;
} {
  const index = USER_DOCS.findIndex((doc) => doc.slug === slug);
  if (index === -1) return {};
  return {
    prev: index > 0 ? USER_DOCS[index - 1] : undefined,
    next: index < USER_DOCS.length - 1 ? USER_DOCS[index + 1] : undefined,
  };
}
