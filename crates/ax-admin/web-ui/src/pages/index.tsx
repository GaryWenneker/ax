import type { Tool } from '../api';
import type { PageId } from '../pages';
import { AgentsPage as PolicyAgentsPage } from './agents';
import { CapturePage } from './capture';
import { ArchitecturePage } from './architecture';
import { ExplorePage } from './explore';
import { SearchPage } from './search';
import { SymbolPage } from './symbol';
import { AgentSessionsPage, VaultPage } from './memory';
import { HistoryPage } from './history';
import { ProjectMemoryPage } from './projectMemory';
import { ArtifactsPage } from './artifacts';
import { IntelPage } from './intel';
import { FilesPage } from './files';
import { OfflinePage } from './offline';
import { BridgePage } from './bridge';
import { OperationsPage } from './operations';
import { StatsPage } from './stats';
import { LogsPage } from './logs';
import { PreflightQualityPage } from './preflightQuality';
import { UsagePage } from './usage';
import { OverviewPage } from './overview';
import { PolicyPage } from './policy';
import { SettingsPage } from './settings';
import { SpecsPage } from './specs';
import { ToolsPage } from './tools';
import { EnvironmentsPage } from './environments';
import { AuditPage, BudgetsPage, OverviewPage as AgentOverviewPage, RunsPage, VendorsPage, WorkersPage, WorkflowsPage } from './orchestration';
import { EventsPage, SchedulesPage } from './orchestrationScheduling';

export function PageView({ page, tools, pages }: { page: PageId; tools: readonly Tool[]; pages: readonly PageId[] }) {
  switch (page) {
    case 'overview': return <OverviewPage tools={tools} pages={pages} />;
    case 'memory-vault': return <VaultPage tools={tools} pages={pages} />;
    case 'memory-history': return <HistoryPage pages={pages} />;
    case 'memory-notes': return <ProjectMemoryPage />;
    case 'memory-intel': return <IntelPage pages={pages} />;
    case 'memory-artifacts': return <ArtifactsPage pages={pages} />;
    case 'memory-sessions': return <AgentSessionsPage tools={tools} pages={pages} />;
    case 'activity-stats': return <StatsPage tools={tools} />;
    case 'code-search': return <SearchPage />;
    case 'code-symbol': return <SymbolPage tools={tools} />;
    case 'code-explore': return <ExplorePage />;
    case 'code-architecture': return <ArchitecturePage tools={tools} />;
    case 'shared-rules': return <PolicyPage kind="rule" tools={tools} />;
    case 'shared-skills': return <PolicyPage kind="skill" tools={tools} />;
    case 'shared-agents': return <PolicyAgentsPage tools={tools} pages={pages} />;
    case 'policy-specs': return <SpecsPage tools={tools} />;
    case 'shared-capture': return <CapturePage tools={tools} />;
    case 'system-operations': return <OperationsPage tools={tools} />;
    case 'system-offline': return <OfflinePage />;
    case 'system-settings': return <SettingsPage tools={tools} />;
    case 'code-files': return <FilesPage />;
    case 'activity-usage': return <UsagePage tools={tools} />;
    case 'activity-bridge': return <BridgePage pages={pages} />;
    case 'activity-logs': return <LogsPage pages={pages} />;
    case 'activity-preflight': return <PreflightQualityPage pages={pages} />;
    case 'system-environments': return <EnvironmentsPage />;
    case 'tools': return <ToolsPage tools={tools} />;
    case 'agent-overview': return <AgentOverviewPage />;
    case 'agent-schedules': return <SchedulesPage />;
    case 'agent-workflows': return <WorkflowsPage />;
    case 'agent-runs': return <RunsPage />;
    case 'agent-workers': return <WorkersPage />;
    case 'agent-vendors': return <VendorsPage />;
    case 'agent-events': return <EventsPage />;
    case 'agent-budgets': return <BudgetsPage />;
    case 'agent-audit': return <AuditPage />;
    default: {
      // A page added to `PageId` must be given a view here.
      const unknown: never = page;
      return unknown;
    }
  }
}
