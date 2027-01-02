/// Internal size limit helpers shared by the writers of AnalysisCache.
/// Every function runs on the connection of the cache while its lock is held.

#pragma once

#include "analysis/CacheLimits.h"
#include "analysis/Sqlite.h"

namespace audiobatch
{
[[nodiscard]] CacheLimits readCacheLimits(sqlite3& database, sqlite::StatementCache& statements);

void enforceCacheLimits(sqlite3& database, sqlite::StatementCache& statements);
void enforceTotalCacheLimit(sqlite3& database, sqlite::StatementCache& statements);
}  // namespace audiobatch
