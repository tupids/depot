require "./migrations/*"

class Database::Migrations::Migrator
  Log                 = ::Log.for(self)
  TABLE_NAME          = "patchy_migrations"
  MIGRATE_INSTRUCTION = "Run `patchy --migrate` to apply the migration(s)."

  class_getter migrations = [] of Database::Migrations::Migration.class

  def initialize(@db : DB::Database)
  end

  def migrate
    create_migrations_table
    versions = load_versions

    ran_migration = false
    load_migrations.sort_by(&.version)
      .each do |migration|
        next if versions.includes?(migration.version)

        Log.info &.emit("Running migration: #{migration.class.name}")
        migration.migrate
        ran_migration = true
      end

    Log.info &.emit("No migrations to run.") unless ran_migration
  end

  def check_pending_migrations
    # for a check, we don't need to create the migrations table if it doesn't exist yet
    # only create the migrations table on a migrate command
    versions = migrations_table_exists? ? load_versions : [] of Int64

    pending_migrations = load_migrations.sort_by(&.version)
      .reject { |migration| versions.includes?(migration.version) }

    return if pending_migrations.empty?

    # Migrations flagged as automatic are applied on startup, the rest are left
    # for `patchy --migrate` to handle.
    automatic, manual = pending_migrations.partition(&.automatic?)

    unless automatic.empty?
      create_migrations_table
      automatic.each do |migration|
        Log.info &.emit("Running migration: #{migration.class.name}")
        migration.migrate
      end
    end

    return if manual.empty?

    if manual.any?(&.required?)
      Log.error &.emit("There are pending migrations and the application is unable to continue. #{MIGRATE_INSTRUCTION}")
      exit 1
    else
      Log.warn &.emit("There are pending migrations. #{MIGRATE_INSTRUCTION}")
    end
  end

  private def load_migrations : Array(Database::Migrations::Migration)
    self.class.migrations.map(&.new(@db))
  end

  private def load_versions : Array(Int64)
    @db.query_all("SELECT version FROM #{TABLE_NAME}", as: Int64)
  end

  private def migrations_table_exists? : Bool
    sql = <<-SQL
      SELECT EXISTS
      (
        SELECT 1 FROM
        sqlite_schema
        WHERE type = 'table'
        AND name = '#{TABLE_NAME}'
      )
      SQL

    result = @db.query_one(sql, as: Bool)
    Log.trace &.emit("migrations_table_exists?", result: result)
    result
  end

  private def create_migrations_table
    @db.exec <<-SQL
      CREATE TABLE IF NOT EXISTS #{TABLE_NAME} (
        id integer PRIMARY KEY,
        version integer NOT NULL
      )
      SQL
  end
end
