require "../../spec_helper"

# src/routes/public/delete.cr
describe "GET /-/delete" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port) }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "deletes the file that belongs to the key" do
    upload = JSON.parse(server.upload([{"empty.jpg", image}]).body)
    id = upload["id"].as_s

    response = server.get("/-/delete?key=#{upload["deleteKey"].as_s}")

    response.status_code.should eq(200)
    JSON.parse(response.body)["message"].as_s.should contain(id)
    server.stored_files.should be_empty
    server.raw_get("/-/file/#{id}.jpg").status.should eq(404)
  end

  it "requires a delete key" do
    server.get("/-/delete").status_code.should eq(400)
  end

  it "answers 404 for a key that does not exist" do
    server.get("/-/delete?key=doesnotexist").status_code.should eq(404)
  end
end
