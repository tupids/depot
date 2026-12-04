_: {
  # The "AWS services" monitor, which follows the spend of every service on its own. An account can
  # have only one monitor of this kind.
  resource.aws_ce_anomaly_monitor.services = {
    name = "tupids-services";
    monitor_type = "DIMENSIONAL";
    monitor_dimension = "SERVICE";
  };

  resource.aws_ce_anomaly_subscription.daily = {
    name = "tupids-daily";
    # An email subscriber can only get the daily or weekly summary. Immediate alerts need an SNS
    # topic.
    frequency = "DAILY";
    monitor_arn_list = ["\${aws_ce_anomaly_monitor.services.arn}"];
    subscriber = {
      type = "EMAIL";
      # budget.nix declares the variable.
      address = "\${var.runs_on_email}";
    };

    # A normal month is far below the budget of 200 USD, so an anomaly that costs 10 USD is already
    # worth a look.
    threshold_expression.dimension = {
      key = "ANOMALY_TOTAL_IMPACT_ABSOLUTE";
      match_options = ["GREATER_THAN_OR_EQUAL"];
      values = ["10"];
    };
  };
}
