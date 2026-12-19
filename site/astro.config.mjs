// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { pageLockScript } from './src/lib/page-lock.ts';

// https://getax.wenneker.io
// GitHub Pages project mirror sets SITE_BASE=/ax. The canonical site stays at /.
const siteBase = process.env.SITE_BASE || '/';

export default defineConfig({
	site: 'https://getax.wenneker.io',
	base: siteBase,
	// The headless guide was called "Headless Linux build"; old links keep working.
	redirects: {
		'/guides/headless-linux': '/guides/headless-ax/',
	},
	integrations: [
		starlight({
			title: 'ax',
			description:
				'Understand code. Preserve context. Guide every agent. Ax connects code intelligence, memory, policy and MCP.',
			favicon: '/favicon.svg',
				head: [
					{
					tag: 'script',
					content: pageLockScript(),
				},
				{
					tag: 'script',
					content:
						"if(!localStorage.getItem('starlight-theme')){try{localStorage.setItem('starlight-theme','dark')}catch(e){}document.documentElement.dataset.theme='dark';document.documentElement.style.colorScheme='dark'}",
				},
				{
					tag: 'script',
					content: `(function(){
  var box,img;
  function open(src,alt){
    if(!box){
      box=document.createElement('div');box.className='ax-lightbox';
      box.innerHTML='<button class="ax-lightbox-close" aria-label="Close">&times;</button><img />';
      img=box.querySelector('img');
      box.addEventListener('click',function(e){if(e.target!==img)close()});
      box.querySelector('.ax-lightbox-close').addEventListener('click',close);
      document.body.appendChild(box);
    }
    img.src=src;img.alt=alt||'';
    requestAnimationFrame(function(){box.classList.add('open')});
    document.addEventListener('keydown',onKey);
  }
  function close(){
    if(!box)return;box.classList.remove('open');
    document.removeEventListener('keydown',onKey);
  }
  function onKey(e){if(e.key==='Escape')close()}
  document.addEventListener('click',function(e){
    var t=e.target;
    if(t.tagName==='IMG'&&t.closest('.sl-markdown-content')&&!t.closest('a')){
      e.preventDefault();open(t.src,t.alt);
    }
  });
})();`,
				},
				{
					tag: 'script',
					content: `(function(){
  function axFocusableCode(){
    document.querySelectorAll('.expressive-code pre').forEach(function(pre){
      if(!pre.hasAttribute('tabindex')) pre.setAttribute('tabindex','0');
    });
  }
  if(document.readyState==='loading') document.addEventListener('DOMContentLoaded',axFocusableCode);
  else axFocusableCode();
  document.addEventListener('astro:page-load',axFocusableCode);
})();`,
				},
				{
					tag: 'script',
					content: `(function(){
  function axStripPagefindTitle(root){
    (root||document).querySelectorAll('.pagefind-ui__search-input[title], input.pagefind-ui__search-input').forEach(function(el){
      var t=el.getAttribute('title');
      if(!t) return;
      if(!el.getAttribute('aria-label')){
        el.setAttribute('aria-label', el.getAttribute('placeholder')||t||'Search');
      }
      el.removeAttribute('title');
    });
  }
  function axWatchPagefind(){
    axStripPagefindTitle();
    if(window.__axPagefindTitleWatch) return;
    window.__axPagefindTitleWatch=true;
    var obs=new MutationObserver(function(muts){
      for(var i=0;i<muts.length;i++){
        var m=muts[i];
        if(m.type==='attributes'&&m.attributeName==='title'&&m.target&&m.target.removeAttribute){
          if(m.target.classList&&m.target.classList.contains('pagefind-ui__search-input')){
            axStripPagefindTitle(m.target.parentElement||document);
          }
        }
        if(m.addedNodes&&m.addedNodes.length) axStripPagefindTitle();
      }
    });
    obs.observe(document.documentElement,{subtree:true,childList:true,attributes:true,attributeFilter:['title']});
  }
  if(document.readyState==='loading') document.addEventListener('DOMContentLoaded',axWatchPagefind);
  else axWatchPagefind();
  document.addEventListener('astro:page-load',function(){window.__axPagefindTitleWatch=false;axWatchPagefind();});
})();`,
				},
			],
			social: [
				{
					icon: 'github',
					label: 'GitHub',
					href: 'https://github.com/GaryWenneker/ax',
				},
			],
			customCss: [
								'./src/styles/theme.css',
			],
				components: {
					Head: './src/components/Head.astro',
					Header: './src/components/Header.astro',
					ThemeSelect: './src/components/ThemeSelect.astro',
					SiteTitle: './src/components/SiteTitle.astro',
					SocialIcons: './src/components/SocialIcons.astro',
				},
			expressiveCode: {
				themes: ['github-dark'],
				styleOverrides: {
					borderRadius: '10px',
					borderColor: 'transparent',
					borderWidth: '0px',
					codeFontFamily: "ui-monospace, SFMono-Regular, 'SF Mono', Menlo, Consolas, monospace",
					codeBackground: '#141414',
				},
			},
			sidebar: [
				{
					label: 'Getting Started',
					items: [
						{ label: 'Introduction', slug: 'getting-started/introduction' },
						{ label: 'Quickstart', slug: 'getting-started/quickstart' },
						{ label: 'Installation', slug: 'getting-started/installation' },
						{ label: 'Configuration', slug: 'getting-started/configuration' },
						{ label: 'Your First Graph', slug: 'getting-started/your-first-graph' },
						{ label: 'Next Steps', slug: 'getting-started/next-steps' },
					],
				},
				{
					label: 'Core Concepts',
					items: [
						{ label: 'How It Works', slug: 'core-concepts/how-it-works' },
						{ label: 'The Knowledge Graph', slug: 'core-concepts/knowledge-graph' },
						{ label: 'Resolution & Frameworks', slug: 'core-concepts/resolution' },
					],
				},
				{
					label: 'ax: CLI and MCP',
					items: [
						{ label: 'Indexing a Project', slug: 'guides/indexing' },
						{ label: 'Agents, schedules and workflows', slug: 'guides/agent-orchestration' },
						{ label: 'Workspaces (monorepo)', slug: 'guides/workspaces' },
						{ label: 'Extractor plugins', slug: 'guides/plugins' },
						{ label: 'LSP enrichment', slug: 'guides/lsp' },
						{ label: 'Architecture Insights', slug: 'guides/architecture-insights' },
						{ label: 'Framework Routes', slug: 'guides/framework-routes' },
						{ label: 'Open Knowledge Format (OKF)', slug: 'guides/okf' },
						{ label: 'Policy Engine', slug: 'guides/policy-engine' },
						{ label: 'Optional skills and rules', slug: 'guides/skills-and-rules' },
						{ label: 'Global rules and skills', slug: 'guides/global-policy' },
						{ label: 'Emoji in agent answers', slug: 'guides/emoji-moments' },
						{ label: 'Remote Policy Share', slug: 'guides/policy-sharing' },
						{ label: 'Shared by Colleagues', slug: 'guides/shared-by-colleagues' },
						{ label: 'CLI-only mode', slug: 'guides/cli-only' },
						{ label: 'Agent hooks', slug: 'guides/agent-hooks' },
						{ label: 'Memory', slug: 'guides/memory' },
						{ label: 'Project memory', slug: 'guides/project-memory' },
						{ label: 'Project intelligence', slug: 'guides/project-intelligence' },
						{ label: 'Work tracker', slug: 'guides/work-tracker' },
						{ label: 'Agent bridge', slug: 'guides/bridge' },
						{ label: 'Import agent chats', slug: 'guides/import-chats' },
						{ label: 'Semantic search', slug: 'guides/semantic-search' },
						{ label: 'Offline memory', slug: 'guides/offline-memory' },
						{ label: 'Smart Output', slug: 'guides/smart-output' },
						{ label: 'Token Savings', slug: 'guides/token-savings' },
						{ label: 'Agent budget', slug: 'guides/budget' },
						{ label: 'MCP Logging & Quality', slug: 'guides/mcp-quality' },
						{ label: 'Affected Tests in CI', slug: 'guides/affected-tests' },
						{ label: 'Dependency lifecycle security', slug: 'guides/dependency-lifecycle' },
						{ label: 'Pi integration', slug: 'guides/pi' },
					],
				},
				{
					label: 'AX Admin',
					items: [
						{ label: 'AX Admin', slug: 'guides/remote-admin' },
						{ label: 'Overview page', slug: 'admin/overview' },
						{
							label: 'Policy',
							collapsed: true,
							items: [
								{ label: 'Rules', slug: 'admin/shared-rules' },
								{ label: 'Skills', slug: 'admin/shared-skills' },
								{ label: 'Agents', slug: 'admin/shared-agents' },
								{ label: 'Specs & plans', slug: 'admin/policy-specs' },
								{ label: 'Capture', slug: 'admin/shared-capture' },
							],
						},
						{
							label: 'Orchestration',
							collapsed: true,
							items: [
								{ label: 'Overview', slug: 'admin/agent-overview' },
								{ label: 'Schedules', slug: 'admin/agent-schedules' },
								{ label: 'Workflows', slug: 'admin/agent-workflows' },
								{ label: 'Runs', slug: 'admin/agent-runs' },
								{ label: 'Events', slug: 'admin/agent-events' },
								{ label: 'Workers', slug: 'admin/agent-workers' },
								{ label: 'Vendors', slug: 'admin/agent-vendors' },
								{ label: 'Budgets', slug: 'admin/agent-budgets' },
								{ label: 'Audit trail', slug: 'admin/agent-audit' },
							],
						},
						{
							label: 'Code',
							collapsed: true,
							items: [
								{ label: 'Search', slug: 'admin/code-search' },
								{ label: 'Symbol', slug: 'admin/code-symbol' },
								{ label: 'Explore', slug: 'admin/code-explore' },
								{ label: 'Architecture', slug: 'admin/code-architecture' },
								{ label: 'Files', slug: 'admin/code-files' },
							],
						},
						{
							label: 'Reference',
							collapsed: true,
							items: [
								{ label: 'Vault', slug: 'admin/memory-vault' },
								{ label: 'History', slug: 'admin/memory-history' },
								{ label: 'Project memory', slug: 'admin/memory-notes' },
								{ label: 'Project intelligence', slug: 'admin/memory-intel' },
								{ label: 'Artifacts', slug: 'admin/memory-artifacts' },
								{ label: 'Sessions', slug: 'admin/memory-sessions' },
							],
						},
						{
							label: 'Activity',
							collapsed: true,
							items: [
								{ label: 'Call log', slug: 'admin/activity-logs' },
								{ label: 'Preflight quality', slug: 'admin/activity-preflight' },
								{ label: 'Stats', slug: 'admin/activity-stats' },
								{ label: 'Usage', slug: 'admin/activity-usage' },
								{ label: 'Agent bridge', slug: 'admin/activity-bridge' },
							],
						},
						{
							label: 'System',
							collapsed: true,
							items: [
								{ label: 'Index & sync', slug: 'admin/system-operations' },
								{ label: 'Offline & recovery', slug: 'admin/system-offline' },
								{ label: 'Settings', slug: 'admin/system-settings' },
								{ label: 'Environments', slug: 'admin/system-environments' },
								{ label: 'Tools', slug: 'admin/tools' },
							],
						},
					],
				},
				{
					label: 'Run and deploy',
					items: [
						{ label: 'Deployment Center', link: '/deploy/' },
						{ label: 'Headless ax', slug: 'guides/headless-ax' },
						{ label: 'Remote MCP & OAuth', slug: 'guides/remote-mcp' },
					],
				},
				{
					label: 'Full ax (not released)',
					items: [
						{ label: 'Headless ax and ax-admin', slug: 'guides/phase-out' },
						{ label: 'Command Center', slug: 'guides/command-center', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Command Center walkthrough', slug: 'guides/command-center-walkthrough', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Desktop Client', slug: 'guides/desktop-client', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Share Command Center', slug: 'guides/share', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Cloudflare Tunnel', slug: 'guides/cloudflare', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Obsidian Vault', slug: 'guides/obsidian-vault', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Standalone server & replicas', slug: 'guides/standalone-ax', badge: { text: 'Not released', variant: 'caution' } },
						{ label: 'Command Center HTTP API', slug: 'reference/web-api', badge: { text: 'Not released', variant: 'caution' } },
					],
				},
				{
					label: 'Reference',
					items: [
						{ label: 'CLI', slug: 'reference/cli' },
						{ label: 'MCP Server', slug: 'reference/mcp-server' },
						{ label: 'Answer tools', slug: 'reference/answer-tools' },
						{ label: 'Integrations', slug: 'reference/integrations' },
						{ label: 'Rust API', slug: 'reference/api' },
						{ label: 'Languages', slug: 'reference/languages' },
						{ label: 'Signatures and privacy', slug: 'reference/code-signing' },
					],
				},
				{ label: 'Troubleshooting', slug: 'troubleshooting' },
			],
		}),
	],
});
