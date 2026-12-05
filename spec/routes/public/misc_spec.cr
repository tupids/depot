require "../../spec_helper"

# src/routes/public/misc.cr and src/routes/public/views.cr
describe "misc public routes" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, size_limit: 10) }
  after_all { server.stop }

  it "answers health checks" do
    response = server.get("/-/healthz")

    response.status_code.should eq(200)
    response.body.should eq("OK")
  end

  it "reports the stats as json" do
    response = server.get("/-/api/stats")

    response.status_code.should eq(200)
    response.headers["Content-Type"].should contain("application/json")
    body = JSON.parse(response.body)
    body["filesHosted"].as_i.should eq(0)
    body["maxUploadSize"].as_s.should eq("10")
    body["filenameLength"].as_i.should eq(5)
  end

  it "serves a sharex config pointing at the upload route" do
    response = server.get("/-/info/sharex.sxcu")

    response.status_code.should eq(200)
    response.headers["Content-Disposition"].should contain("attachment")
    response.body.should contain("/-/upload")
  end

  it "serves the index page" do
    response = server.get("/")

    response.status_code.should eq(200)
    response.body.downcase.should contain("<html")
  end
end
