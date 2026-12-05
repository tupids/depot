require "../spec_helper"
require "../../src/database/migration"
require "../../src/database/migrator"

# src/database/migrations
private def with_tmp_db(&block : DB::Database ->) : Nil
  dir = PatchyTest.mktempdir
  database = DB.open("sqlite3://#{File.join(dir, "db.sqlite3")}")

  begin
    block.call(database)
  ensure
    database.close
    FileUtils.rm_rf(dir)
  end
end

private def columns(db : DB::Database) : Hash(String, Int64)
  db.query_all("SELECT name, \"notnull\" FROM pragma_table_info('files')", as: {String, Int64}).to_h
end

describe Database::Migrations::Migrator do
  it "applies every migration to an empty database" do
    with_tmp_db do |db|
      Database::Migrations::Migrator.new(db).migrate

      versions = db.query_all("SELECT version FROM patchy_migrations ORDER BY version", as: Int64)
      versions.should eq([1_i64, 2_i64, 3_i64, 5_i64])

      schema = columns(db)
      schema["size"].should eq(0)
      schema["ip"].should eq(0)
      schema["filename"].should eq(1)
      db.query_one("SELECT COUNT(*) FROM files", as: Int64).should eq(0)
    end
  end

  it "is idempotent" do
    with_tmp_db do |db|
      migrator = Database::Migrations::Migrator.new(db)
      migrator.migrate
      migrator.migrate

      db.query_one("SELECT COUNT(*) FROM patchy_migrations", as: Int64).should eq(4)
    end
  end

  it "keeps the rows of an existing database when it rebuilds the files table" do
    with_tmp_db do |db|
      # The schema as it looked before 0005: `ip` still NOT NULL.
      db.exec <<-SQL
        CREATE TABLE files
        (
          original_filename text not null,
          filename text not null,
          extension text not null,
          uploaded_at integer not null,
          checksum text,
          ip text not null,
          delete_key text not null,
          thumbnail text,
          size integer,
          PRIMARY KEY(filename)
        )
        SQL
      db.exec "CREATE TABLE patchy_migrations (id integer PRIMARY KEY, version integer NOT NULL)"
      db.exec "INSERT INTO patchy_migrations (version) VALUES (1), (2), (3)"
      db.exec <<-SQL
        INSERT INTO files (original_filename, filename, extension, uploaded_at, checksum, ip, delete_key, size)
        VALUES ('a.png', 'AAA', '.png', 1, 'sha1-a', '10.0.0.1', 'key-a', 12),
               ('b.png', 'BBB', '.png', 2, NULL, '10.0.0.2', 'key-b', 34)
        SQL

      Database::Migrations::Migrator.new(db).migrate

      db.query_all("SELECT filename, ip, size FROM files ORDER BY filename", as: {String, String, Int64})
        .should eq([{"AAA", "10.0.0.1", 12_i64}, {"BBB", "10.0.0.2", 34_i64}])
      columns(db)["ip"].should eq(0)
    end
  end

  it "accepts a NULL ip once migrated" do
    with_tmp_db do |db|
      Database::Migrations::Migrator.new(db).migrate

      db.exec <<-SQL
        INSERT INTO files (original_filename, filename, extension, uploaded_at, delete_key, ip)
        VALUES ('a.png', 'AAA', '.png', 1, 'key-a', NULL)
        SQL

      db.query_one("SELECT COUNT(*) FROM files WHERE ip IS NULL", as: Int64).should eq(1)
    end
  end
end
