require "../../spec_helper"

# src/routes/admin/all_files.cr
describe "GET /-/api/admin/allfiles" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "spec-key") }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "lists every stored file" do
    first = JSON.parse(server.upload([{"a.jpg", image}]).body)["id"].as_s
    second = JSON.parse(server.upload([{"b.jpg", image}]).body)["id"].as_s

    response = server.get("/-/api/admin/allfiles", headers: PatchyTest.api_headers("spec-key"))

    response.status_code.should eq(200)
    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(2)
    body["failed"].as_i.should eq(0)
    body["successfulFiles"].as_h.keys.sort!.should eq([first, second].sort)
  end
end

describe "GET /-/api/admin/allfiles on an empty instance" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "spec-key") }
  after_all { server.stop }

  it "answers with an empty list" do
    response = server.get("/-/api/admin/allfiles", headers: PatchyTest.api_headers("spec-key"))

    response.status_code.should eq(200)
    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(0)
    body["failed"].as_i.should eq(0)
    body["successfulFiles"].as_h.should be_empty
  end
end
