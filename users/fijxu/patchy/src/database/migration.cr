abstract class Database::Migrations::Migration
  macro inherited
    Migrator.migrations << self
  end

  @@version : Int64?
  @@required : Bool = false
  @@automatic : Bool = true

  def self.version(version : Int32 | Int64)
    @@version = version.to_i64
  end

  def self.required(required : Bool)
    @@required = required
  end

  def self.automatic(automatic : Bool)
    @@automatic = automatic
  end

  getter? completed = false

  def initialize(@db : DB::Database)
  end

  abstract def up(conn : DB::Connection)

  def migrate
    # migrator already ignores completed migrations
    # but this is an extra check to make sure a migration doesn't run twice
    return if completed?

    @db.transaction do |txn|
      up(txn.connection)
      track(txn.connection)
      @completed = true
    end
  end

  def version : Int64
    @@version || raise "#{self.class.name}: no version declared, add `version <n>` to the migration"
  end

  def required? : Bool
    @@required
  end

  def automatic? : Bool
    @@automatic
  end

  private def track(conn : DB::Connection)
    conn.exec("INSERT INTO #{Migrator::TABLE_NAME} (version) VALUES ($1)", version)
  end
end
