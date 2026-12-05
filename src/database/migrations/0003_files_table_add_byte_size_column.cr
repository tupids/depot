module Database::Migrations::Migrations
  class AddSizeColumnFilesTable < Database::Migrations::Migration
    version 3
    required true
    automatic true

    def up(conn : DB::Connection)
      conn.exec(<<-SQL
        ALTER TABLE files
        ADD COLUMN size integer
        SQL
      )
    end
  end
end
