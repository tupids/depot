module Routes::Admin
  extend self

  # /-/api/admin/allfiles
  # curl -H "X-Api-Key: ***" http://localhost:8080/-/api/admin/allfiles | jq
  def retrieve_all_files(env : HTTP::Server::Context) : String?
    res = FileinfoResponse.new

    Database::Files.select_all.each do |fileinfo|
      res.add_successful(fileinfo.filename, fileinfo)
    end

    res.to_json
  end
end
