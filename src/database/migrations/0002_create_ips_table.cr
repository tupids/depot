module Database::Migrations::Migrations
  class CreateIpsTable < Database::Migrations::Migration
    version 2
    required true
    automatic true

    def up(conn : DB::Connection)
      conn.exec(<<-SQL
        CREATE TABLE IF NOT EXISTS ips
        (
          ip text,
          count integer DEFAULT 0,
          date integer,
          PRIMARY KEY(ip)
        )
        SQL
      )
    end
  end
end
